//! A small client for the Gmail endpoints Paperplane uses. Mail content never reaches a log.

mod types;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE;
use bytes::Bytes;
use futures::future::try_join_all;
use paperplane_core::{
    AccessTokens, AccountId, AuthError, CoreError, CoreResult, LabelColor, SystemLabel,
};
use reqwest::header::CONTENT_TYPE;
use reqwest::{RequestBuilder, Response, StatusCode, Url};
use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use tokio::sync::Semaphore;

use crate::profile::ErrorBody;
use crate::token::error_chain;

pub use types::{
    GmailLabel, GmailMessage, GmailProfile, History, HistoryRecord, LabelChange, MessageChange,
    MessageRef, RawMessage, SendAs,
};
use types::{
    HistoryPage, LabelEdit, LabelList, LabelPatch, MessagePage, NewGmailLabel, NewLabelColor,
    Outgoing, SendAsList,
};

const MAILBOX_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

const MAX_IN_FLIGHT: usize = 10;

/// The most Gmail returns per page of messages or history.
const PAGE_SIZE: usize = 500;

/// Without it, a connection that dies while the Mac sleeps would hang the sync for good.
const TIMEOUT: Duration = Duration::from_secs(30);

/// For whole messages, which Gmail allows up to 25 MB of attachments.
const RAW_TIMEOUT: Duration = Duration::from_secs(180);

/// The biggest message sent as base64url in JSON. Bigger ones are uploaded, which adds nothing
/// to their size.
const MAX_JSON_MESSAGE: usize = 1_000_000;

/// How fast an upload must be, in bytes per second, to finish in time.
const SLOWEST_UPLOAD: usize = 100_000;

const FIRST_DELAY: Duration = Duration::from_secs(1);

/// Six doublings from the first delay: 1, 2, 4, 8, 16 and 32 seconds.
const MAX_RETRIES: u32 = 6;

/// Whether Gmail may get the same request twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Repeat {
    Safe,
    /// Only when Gmail surely did not act on it. Where that is unknown, the request fails with
    /// `CoreError::SendUnconfirmed`.
    OnlyIfUntouched,
}

/// The Gmail API for every account. Clones share the per-account request limit.
#[derive(Clone)]
pub struct GmailApi {
    http: reqwest::Client,
    base: Url,
    /// The same mailbox, for requests that upload a message.
    upload_base: Url,
    first_delay: Duration,
    slots: Arc<Mutex<HashMap<AccountId, Arc<Semaphore>>>>,
}

impl GmailApi {
    pub fn new(http: reqwest::Client) -> Self {
        let base = Url::parse(MAILBOX_URL).expect("MAILBOX_URL is a valid URL");
        Self::with_base(http, base, FIRST_DELAY)
    }

    pub(crate) fn with_base(http: reqwest::Client, base: Url, first_delay: Duration) -> Self {
        // Google puts `/upload` in front of the path of every method that takes uploads.
        let mut upload_base = base.clone();
        upload_base.set_path(&format!("/upload{}", base.path()));
        Self {
            http,
            base,
            upload_base,
            first_delay,
            slots: Arc::default(),
        }
    }

    pub fn mailbox(&self, account: AccountId, tokens: Arc<dyn AccessTokens>) -> Mailbox {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let slots = slots
            .entry(account)
            .or_insert_with(|| Arc::new(Semaphore::new(MAX_IN_FLIGHT)))
            .clone();
        Mailbox {
            api: self.clone(),
            account,
            tokens,
            slots,
        }
    }
}

/// One account's mailbox. Every call adds the access token and retries when Gmail is busy.
#[derive(Clone)]
pub struct Mailbox {
    api: GmailApi,
    account: AccountId,
    tokens: Arc<dyn AccessTokens>,
    slots: Arc<Semaphore>,
}

impl Mailbox {
    pub async fn profile(&self) -> CoreResult<GmailProfile> {
        self.get(&["profile"], &[], "profile").await
    }

    pub async fn labels(&self) -> CoreResult<Vec<GmailLabel>> {
        let list: LabelList = self.get(&["labels"], &[], "label list").await?;
        Ok(list.labels)
    }

    /// `None` if the label no longer exists.
    pub async fn label(&self, id: &str) -> CoreResult<Option<GmailLabel>> {
        self.find(&["labels", id], &[], "label").await
    }

    /// The newest `limit` messages, newest first, under `label` and matching `search`,
    /// which takes the same syntax as Gmail's search box.
    pub async fn message_refs(
        &self,
        label: Option<&str>,
        search: Option<&str>,
        limit: usize,
    ) -> CoreResult<Vec<MessageRef>> {
        let mut found: Vec<MessageRef> = Vec::new();
        let mut page_token: Option<String> = None;
        while found.len() < limit {
            let page_size = (limit - found.len()).min(PAGE_SIZE).to_string();
            let mut query = vec![("maxResults", page_size.as_str())];
            query.extend(label.map(|id| ("labelIds", id)));
            query.extend(search.map(|q| ("q", q)));
            query.extend(page_token.as_deref().map(|token| ("pageToken", token)));

            let page: MessagePage = self.get(&["messages"], &query, "message list").await?;
            found.extend(page.messages);
            page_token = page.next_page_token;
            if page_token.is_none() {
                break;
            }
        }
        found.truncate(limit);
        Ok(found)
    }

    /// A message without its body. `None` if it no longer exists.
    pub async fn message(&self, id: &str) -> CoreResult<Option<GmailMessage>> {
        let query = [
            ("format", "metadata"),
            ("metadataHeaders", "From"),
            ("metadataHeaders", "To"),
            ("metadataHeaders", "Subject"),
            ("metadataHeaders", "Date"),
            ("metadataHeaders", "Cc"),
            ("metadataHeaders", "Reply-To"),
            ("metadataHeaders", "Message-ID"),
            ("metadataHeaders", "References"),
        ];
        self.find(&["messages", id], &query, "message").await
    }

    /// `None` if the message no longer exists.
    pub async fn raw_message(&self, id: &str) -> CoreResult<Option<RawMessage>> {
        let query = [("format", "raw")];
        self.find_within(RAW_TIMEOUT, &["messages", id], &query, "message body")
            .await
    }

    /// Fetches messages side by side, in the order of `ids`. Ones deleted since they were
    /// listed are left out.
    pub async fn messages(&self, ids: &[String]) -> CoreResult<Vec<GmailMessage>> {
        let messages = try_join_all(ids.iter().map(|id| self.message(id))).await?;
        Ok(messages.into_iter().flatten().collect())
    }

    /// Every change since `start`. `None` if that cursor is too old for Gmail to answer, so
    /// only a full sync can catch up.
    pub async fn history(&self, start: &str) -> CoreResult<Option<History>> {
        let page_size = PAGE_SIZE.to_string();
        let mut records = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut query = vec![
                ("startHistoryId", start),
                ("maxResults", page_size.as_str()),
                ("historyTypes", "messageAdded"),
                ("historyTypes", "messageDeleted"),
                ("historyTypes", "labelAdded"),
                ("historyTypes", "labelRemoved"),
            ];
            query.extend(page_token.as_deref().map(|token| ("pageToken", token)));

            let Some(page) = self
                .find::<HistoryPage>(&["history"], &query, "history")
                .await?
            else {
                return Ok(None);
            };
            records.extend(page.history);
            page_token = page.next_page_token;
            if page_token.is_none() {
                return Ok(Some(History {
                    records,
                    history_id: page.history_id,
                }));
            }
        }
    }

    /// Every address the account can send from, with its signature.
    pub async fn send_as(&self) -> CoreResult<Vec<SendAs>> {
        let path = ["settings", "sendAs"];
        let list: SendAsList = self.get(&path, &[], "signature").await?;
        Ok(list.send_as)
    }

    /// Sends a whole message. `None` if the thread no longer exists.
    pub async fn send_message(&self, raw: &[u8], thread: Option<&str>) -> CoreResult<Option<()>> {
        let (path, what) = (["messages", "send"], "outgoing message");
        // The reply's content is never read: the message is out, even if that failed.
        let response = if raw.len() <= MAX_JSON_MESSAGE {
            let encoded = URL_SAFE.encode(raw);
            let body = Outgoing {
                raw: Some(&encoded),
                thread_id: thread,
            };
            let request = |url| self.api.http.post(url).json(&body);
            let url = endpoint(&self.api.base, &path);
            self.request(TIMEOUT, url, request, what, Repeat::OnlyIfUntouched)
                .await?
        } else {
            let (content_type, body) = upload_body(raw, thread);
            let request = |url| {
                self.api
                    .http
                    .post(url)
                    .query(&[("uploadType", "multipart")])
                    .header(CONTENT_TYPE, &content_type)
                    .body(body.clone())
            };
            let url = endpoint(&self.api.upload_base, &path);
            let timeout = upload_timeout(body.len());
            self.request(timeout, url, request, what, Repeat::OnlyIfUntouched)
                .await?
        };
        Ok(response.map(|_| ()))
    }

    pub async fn trash_thread(&self, id: &str) -> CoreResult<()> {
        let body = LabelEdit::default();
        self.post(&["threads", id, "trash"], &body, "thread").await
    }

    // Gmail's own `untrash` does not promise to bring the thread back to the inbox, and in a
    // second request that could fail with the thread in neither.
    pub async fn restore_thread(&self, id: &str) -> CoreResult<()> {
        let body = LabelEdit {
            add_label_ids: vec![SystemLabel::Inbox.remote_id()],
            remove_label_ids: vec![SystemLabel::Trash.remote_id()],
        };
        self.post(&["threads", id, "modify"], &body, "thread").await
    }

    pub async fn unlabel_thread(&self, id: &str, label: &str) -> CoreResult<()> {
        let body = LabelEdit {
            remove_label_ids: vec![label],
            ..LabelEdit::default()
        };
        self.post(&["threads", id, "modify"], &body, "thread").await
    }

    pub async fn create_label(
        &self,
        name: &str,
        color: Option<LabelColor>,
    ) -> CoreResult<GmailLabel> {
        let body = NewGmailLabel {
            name,
            label_list_visibility: "labelShow",
            message_list_visibility: "show",
            color: color.map(label_color),
        };
        let request = |url| self.api.http.post(url).json(&body);
        self.send(TIMEOUT, &["labels"], request, "new label")
            .await?
            .ok_or(CoreError::NotFound("mailbox"))
    }

    /// Fails with `CoreError::AlreadyExists` when another label has the name.
    pub async fn update_label(
        &self,
        id: &str,
        name: &str,
        color: Option<LabelColor>,
    ) -> CoreResult<GmailLabel> {
        let body = LabelPatch {
            name,
            color: color.map(label_color),
        };
        let request = |url| self.api.http.patch(url).json(&body);
        self.send(TIMEOUT, &["labels", id], request, "label change")
            .await?
            .ok_or(CoreError::NotFound("label"))
    }

    /// The label comes off every message. One already gone is no error.
    pub async fn delete_label(&self, id: &str) -> CoreResult<()> {
        let url = endpoint(&self.api.base, &["labels", id]);
        let request = |url| self.api.http.delete(url);
        self.request(TIMEOUT, url, request, "label deletion", Repeat::Safe)
            .await?;
        Ok(())
    }

    pub async fn label_thread(&self, id: &str, label: &str) -> CoreResult<()> {
        let body = LabelEdit {
            add_label_ids: vec![label],
            ..LabelEdit::default()
        };
        self.post(&["threads", id, "modify"], &body, "thread").await
    }

    pub async fn label_message(&self, id: &str, label: &str) -> CoreResult<()> {
        let body = LabelEdit {
            add_label_ids: vec![label],
            ..LabelEdit::default()
        };
        self.post(&["messages", id, "modify"], &body, "message")
            .await
    }

    // Only for requests that are safe to repeat, since a busy Gmail gets them again.
    async fn post(
        &self,
        path: &[&str],
        body: &(impl Serialize + Sync),
        what: &'static str,
    ) -> CoreResult<()> {
        let request = |url| self.api.http.post(url).json(body);
        self.send::<IgnoredAny>(TIMEOUT, path, request, what)
            .await?
            .ok_or(CoreError::NotFound(what))?;
        Ok(())
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
        what: &'static str,
    ) -> CoreResult<T> {
        self.find(path, query, what)
            .await?
            .ok_or(CoreError::NotFound(what))
    }

    async fn find<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
        what: &'static str,
    ) -> CoreResult<Option<T>> {
        self.find_within(TIMEOUT, path, query, what).await
    }

    async fn find_within<T: DeserializeOwned>(
        &self,
        timeout: Duration,
        path: &[&str],
        query: &[(&str, &str)],
        what: &'static str,
    ) -> CoreResult<Option<T>> {
        let request = |url| self.api.http.get(url).query(query);
        self.send(timeout, path, request, what).await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        timeout: Duration,
        path: &[&str],
        request: impl Fn(Url) -> RequestBuilder + Send + Sync,
        what: &'static str,
    ) -> CoreResult<Option<T>> {
        let url = endpoint(&self.api.base, path);
        let response = self
            .request(timeout, url, request, what, Repeat::Safe)
            .await?;
        let Some(response) = response else {
            return Ok(None);
        };
        response.json().await.map(Some).map_err(|e| {
            // Not the cause: it can quote the mail that failed to parse.
            let error = e.without_url();
            tracing::error!(%error, what, "could not read Gmail's reply");
            CoreError::Network(format!("Gmail's {what} reply could not be read"))
        })
    }

    // `None` when Gmail answers 404. `what` names the request in logs and errors.
    async fn request(
        &self,
        timeout: Duration,
        url: Url,
        request: impl Fn(Url) -> RequestBuilder + Send + Sync,
        what: &'static str,
        repeat: Repeat,
    ) -> CoreResult<Option<Response>> {
        // Held through the waits below, so a busy Gmail gets fewer requests at once.
        let _slot = self
            .slots
            .acquire()
            .await
            .expect("the semaphore is never closed");
        let mut token = self.tokens.get(self.account).await?;
        let mut token_replaced = false;
        let mut retries = 0;
        loop {
            let response = request(url.clone())
                .bearer_auth(token.expose())
                .timeout(timeout)
                .send()
                .await
                .map_err(|e| {
                    let arrived = !e.is_connect();
                    match unreachable_error(e, what) {
                        CoreError::Network(detail)
                            if arrived && repeat == Repeat::OnlyIfUntouched =>
                        {
                            CoreError::SendUnconfirmed(detail)
                        }
                        error => error,
                    }
                })?;

            let status = response.status();
            if status.is_success() {
                return Ok(Some(response));
            }
            if status == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if status == StatusCode::UNAUTHORIZED && !token_replaced {
                tracing::debug!(what, "Gmail rejected the access token, so replacing it");
                token = self.tokens.replace(self.account, token).await?;
                token_replaced = true;
                continue;
            }

            let body = response.json::<ErrorBody>().await.ok();
            let unconfirmed = status.is_server_error() && repeat == Repeat::OnlyIfUntouched;
            let temporary = is_temporary(status, body.as_ref());
            if temporary && !unconfirmed && retries < MAX_RETRIES {
                let delay = delay(self.api.first_delay, retries, fastrand::f64());
                tracing::debug!(%status, what, ?delay, "Gmail is busy, so waiting to retry");
                tokio::time::sleep(delay).await;
                retries += 1;
                continue;
            }

            let read_only = status == StatusCode::FORBIDDEN
                && body
                    .as_ref()
                    .is_some_and(|b| b.has_reason("insufficientPermissions"));
            let message = body.map(ErrorBody::message);
            tracing::warn!(%status, message, what, "Gmail refused the request");
            let detail = format!("Gmail answered the {what} request with {status}");
            return Err(match status {
                _ if read_only => AuthError::MissingScope.into(),
                _ if unconfirmed => CoreError::SendUnconfirmed(detail),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if !temporary => {
                    AuthError::Rejected.into()
                }
                // Gmail's answer when a label's name is taken.
                StatusCode::CONFLICT => CoreError::AlreadyExists(detail),
                _ if status.is_client_error() && !temporary => CoreError::Refused(detail),
                _ => CoreError::Network(detail),
            });
        }
    }
}

fn label_color(color: LabelColor) -> NewLabelColor {
    NewLabelColor {
        background_color: color.background,
        text_color: color.text,
    }
}

fn endpoint(base: &Url, path: &[&str]) -> Url {
    let mut url = base.clone();
    url.path_segments_mut()
        .expect("the base URL has a path")
        .extend(path);
    url
}

/// The Content-Type and body of a multipart upload: the thread as JSON, then the message.
fn upload_body(raw: &[u8], thread: Option<&str>) -> (String, Bytes) {
    // Too long and random to turn up in the message.
    let boundary = format!("{:032x}", fastrand::u128(..));
    let about = Outgoing {
        raw: None,
        thread_id: thread,
    };
    let about = serde_json::to_string(&about).expect("plain strings always serialize");
    let head = format!(
        "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{about}\r\n\
         --{boundary}\r\nContent-Type: message/rfc822\r\n\r\n"
    );
    let tail = format!("\r\n--{boundary}--\r\n");
    let body = [head.as_bytes(), raw, tail.as_bytes()].concat();
    let content_type = format!("multipart/related; boundary={boundary}");
    (content_type, body.into())
}

fn upload_timeout(size: usize) -> Duration {
    let seconds = u64::try_from(size / SLOWEST_UPLOAD).unwrap_or(u64::MAX);
    TIMEOUT.saturating_add(Duration::from_secs(seconds))
}

fn unreachable_error(e: reqwest::Error, what: &str) -> CoreError {
    // The URL can hold a search.
    let error = error_chain(&e.without_url());
    tracing::warn!(error, what, "could not reach Gmail");
    CoreError::Network(format!("could not reach Gmail for the {what}: {error}"))
}

// Gmail reports rate limits as 403 as well as 429, and only the reason tells such a 403 from
// a real refusal.
fn is_temporary(status: StatusCode, body: Option<&ErrorBody>) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || status.is_server_error()
        || (status == StatusCode::FORBIDDEN
            && body.is_some_and(|body| {
                body.has_reason("rateLimitExceeded") || body.has_reason("userRateLimitExceeded")
            }))
}

// Doubles with every retry. `jitter`, from 0 to 1, takes off up to half, so requests that
// failed together do not all come back together.
fn delay(first: Duration, retry: u32, jitter: f64) -> Duration {
    (first * 2_u32.pow(retry)).mul_f64(1.0 - jitter / 2.0)
}

#[cfg(test)]
mod tests;
