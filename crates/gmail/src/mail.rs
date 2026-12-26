use std::collections::HashSet;
use std::sync::Arc;

use futures::future::try_join_all;
use paperplane_core::{
    AccessTokens, AccountId, CoreError, CoreResult, LabelColor, LabelKind, MailChanges,
    MailProvider, MessageBody, MessageFilter, NewLabel, NewMessage, ProviderFuture, ProviderKind,
    ReplyHeaders, SystemLabel, ThreadAction, Timestamp,
};

use crate::api::{GmailApi, GmailLabel, GmailMessage, History, Mailbox, SendAs};
use crate::body;

impl MailProvider for GmailApi {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gmail
    }

    fn list_labels(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Vec<NewLabel>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move { labels_with_counts(&mailbox).await })
    }

    fn current_history_id(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<String> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move { Ok(mailbox.profile().await?.history_id) })
    }

    fn changes_since(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        history_id: String,
    ) -> ProviderFuture<Option<MailChanges>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move { Ok(mailbox.history(&history_id).await?.map(changes)) })
    }

    fn list_messages(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        filter: MessageFilter,
    ) -> ProviderFuture<Vec<String>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            let label = filter.label.map(SystemLabel::remote_id);
            let search = filter
                .max_age_days
                .map(|days| format!("newer_than:{days}d"));
            let refs = mailbox
                .message_refs(label, search.as_deref(), filter.limit)
                .await?;
            Ok(refs.into_iter().map(|r| r.id).collect())
        })
    }

    fn list_older(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
        before: Option<Timestamp>,
        limit: usize,
    ) -> ProviderFuture<Vec<String>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            // Gmail counts `before:` in seconds. Going one past keeps the oldest one's second.
            let search = before.map(|t| format!("before:{}", t.as_millis().div_euclid(1000) + 1));
            let refs = mailbox
                .message_refs(Some(&label), search.as_deref(), limit)
                .await?;
            Ok(refs.into_iter().map(|r| r.id).collect())
        })
    }

    fn fetch_messages(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_ids: Vec<String>,
    ) -> ProviderFuture<Vec<NewMessage>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            let messages = mailbox.messages(&remote_ids).await?;
            Ok(messages.into_iter().map(new_message).collect())
        })
    }

    fn fetch_body(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_id: String,
    ) -> ProviderFuture<Option<MessageBody>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            let message = mailbox.raw_message(&remote_id).await?;
            message.map(|message| body::parse(&message.raw)).transpose()
        })
    }

    fn fetch_attachments(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_id: String,
        positions: Vec<u32>,
    ) -> ProviderFuture<Option<Vec<Vec<u8>>>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            let message = mailbox.raw_message(&remote_id).await?;
            message
                .map(|message| body::contents(&message.raw, &positions))
                .transpose()
        })
    }

    fn signature(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Option<String>> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move { Ok(signature(mailbox.send_as().await?)) })
    }

    fn send_message(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        raw: Vec<u8>,
        thread_remote_id: Option<String>,
    ) -> ProviderFuture<()> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            let mut sent = mailbox
                .send_message(&raw, thread_remote_id.as_deref())
                .await?;
            if sent.is_none() && thread_remote_id.is_some() {
                // Its thread was deleted, and the reply can still go out without it.
                sent = mailbox.send_message(&raw, None).await?;
            }
            sent.ok_or(CoreError::NotFound("mailbox"))
        })
    }

    fn change_thread(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        thread: String,
        newest_message: String,
        action: ThreadAction,
    ) -> ProviderFuture<()> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            match action {
                ThreadAction::Trash => return mailbox.trash_thread(&thread).await,
                ThreadAction::Restore => return mailbox.restore_thread(&thread).await,
                _ => {}
            }
            if let Some(label) = action.removes() {
                mailbox.unlabel_thread(&thread, label.remote_id()).await?;
            }
            if let Some(label) = action.adds() {
                mailbox
                    .label_message(&newest_message, label.remote_id())
                    .await?;
            }
            Ok(())
        })
    }

    fn create_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        name: String,
        color: Option<LabelColor>,
    ) -> ProviderFuture<NewLabel> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move { Ok(new_label(mailbox.create_label(&name, color).await?)) })
    }

    fn update_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
        name: String,
        color: Option<LabelColor>,
    ) -> ProviderFuture<NewLabel> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            let changed = mailbox.update_label(&label, &name, color).await?;
            Ok(new_label(changed))
        })
    }

    fn delete_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
    ) -> ProviderFuture<()> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move { mailbox.delete_label(&label).await })
    }

    fn label_thread(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        thread: String,
        label: String,
        on: bool,
    ) -> ProviderFuture<()> {
        let mailbox = self.mailbox(account, tokens);
        Box::pin(async move {
            if on {
                mailbox.label_thread(&thread, &label).await
            } else {
                mailbox.unlabel_thread(&thread, &label).await
            }
        })
    }
}

async fn labels_with_counts(mailbox: &Mailbox) -> CoreResult<Vec<NewLabel>> {
    let labels = mailbox.labels().await?;
    let counted = try_join_all(labels.into_iter().map(|label| async move {
        if needs_count(&label) {
            // `None` when the label was deleted since it was listed.
            mailbox.label(&label.id).await
        } else {
            Ok(Some(label))
        }
    }))
    .await?;
    Ok(counted.into_iter().flatten().map(new_label).collect())
}

// The list has no counts, and each one costs a request, so ask only for labels that show one.
fn needs_count(label: &GmailLabel) -> bool {
    kind(label) == LabelKind::User
        || SystemLabel::from_remote_id(&label.id) == Some(SystemLabel::Inbox)
}

fn kind(label: &GmailLabel) -> LabelKind {
    if label.kind == "system" {
        LabelKind::System
    } else {
        LabelKind::User
    }
}

fn new_label(label: GmailLabel) -> NewLabel {
    NewLabel {
        kind: kind(&label),
        remote_id: label.id,
        name: label.name,
        unread_count: label.messages_unread.unwrap_or(0),
        color: label.color.and_then(|c| c.background_color),
    }
}

// A message can come up many times in one history. Only where it ended up matters, since core
// fetches it as it is now.
fn changes(history: History) -> MailChanges {
    let mut changes = MailChanges {
        history_id: history.history_id,
        ..MailChanges::default()
    };
    let mut relabelled = vec![];
    for record in history.records {
        changes
            .added
            .extend(record.messages_added.into_iter().map(|c| c.message.id));
        changes
            .deleted
            .extend(record.messages_deleted.into_iter().map(|c| c.message.id));
        for change in record.labels_added {
            let inbox = SystemLabel::Inbox.remote_id();
            if change.label_ids.iter().any(|id| id == inbox) {
                changes.added.push(change.message.id);
            } else {
                relabelled.push(change.message.id);
            }
        }
        relabelled.extend(record.labels_removed.into_iter().map(|c| c.message.id));
    }
    changes.relabelled = relabelled;

    let mut seen = HashSet::new();
    for list in [
        &mut changes.deleted,
        &mut changes.added,
        &mut changes.relabelled,
    ] {
        list.retain(|id| seen.insert(id.clone()));
    }
    changes
}

/// The signature of the account's own address, or else of one it can also send as.
fn signature(mut addresses: Vec<SendAs>) -> Option<String> {
    addresses.sort_by_key(|address| !address.is_primary);
    addresses
        .into_iter()
        .map(|address| address.signature)
        .find(|html| !html.trim().is_empty())
}

fn new_message(message: GmailMessage) -> NewMessage {
    let header = |name| message.header(name).unwrap_or_default().to_owned();
    let has_attachments = message.has_attachments();
    let reply_headers = ReplyHeaders {
        cc_addrs: header("Cc"),
        reply_to: header("Reply-To"),
        message_id: header("Message-ID"),
        references: header("References"),
    };
    NewMessage {
        from_addr: header("From"),
        to_addrs: header("To"),
        subject: header("Subject"),
        // Not the Date header, which the sender writes and can get wrong.
        date: Timestamp::from_millis(message.internal_date),
        snippet: unescape(&message.snippet),
        size: message.size_estimate,
        remote_id: message.id,
        thread_remote_id: message.thread_id,
        label_remote_ids: message.label_ids,
        reply_headers,
        has_attachments,
    }
}

// Undoes the HTML escaping Gmail applies to snippets. `&amp;` goes last, so an escaped
// "&lt;" that was in the mail itself stays as written.
fn unescape(snippet: &str) -> String {
    snippet
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::*;
    use crate::test_util::{FakeTokens, api_for, mount};

    async fn list(server: &MockServer) -> CoreResult<Vec<NewLabel>> {
        api_for(server)
            .list_labels(AccountId::new(1), Arc::new(FakeTokens::default()))
            .await
    }

    #[tokio::test]
    async fn inbox_and_user_labels_get_their_counts() {
        let server = MockServer::start().await;
        mount(
            &server,
            "GET",
            "/me/labels",
            200,
            r#"{"labels":[
                {"id":"INBOX","name":"INBOX","type":"system"},
                {"id":"UNREAD","name":"UNREAD","type":"system"},
                {"id":"CATEGORY_SOCIAL","name":"CATEGORY_SOCIAL","type":"system"},
                {"id":"Label_7","name":"Receipts","type":"user"},
                {"id":"Label_8","name":"Deleted meanwhile","type":"user"}]}"#,
        )
        .await;
        for (id, kind, unread) in [("INBOX", "system", 4), ("Label_7", "user", 2)] {
            mount(
                &server,
                "GET",
                &format!("/me/labels/{id}"),
                200,
                &format!(
                    r#"{{"id":"{id}","name":"{id}","type":"{kind}","messagesUnread":{unread}}}"#
                ),
            )
            .await;
        }

        let labels = list(&server).await.unwrap();

        let got: Vec<_> = labels
            .iter()
            .map(|l| (l.remote_id.as_str(), l.kind, l.unread_count))
            .collect();
        assert_eq!(
            got,
            [
                ("INBOX", LabelKind::System, 4),
                ("UNREAD", LabelKind::System, 0),
                ("CATEGORY_SOCIAL", LabelKind::System, 0),
                ("Label_7", LabelKind::User, 2),
            ]
        );
    }

    #[tokio::test]
    async fn a_reply_without_labels_is_an_error() {
        let server = MockServer::start().await;
        mount(&server, "GET", "/me/labels", 200, "{}").await;
        let result = list(&server).await;
        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
    }

    #[tokio::test]
    async fn the_signature_is_the_accounts_own_if_it_has_one() {
        let address = |signature: &str, primary: bool| {
            format!(
                r#"{{"sendAsEmail":"a@example.com","signature":"{signature}","isPrimary":{primary}}}"#
            )
        };
        for (addresses, expected) in [
            (
                vec![address("Alias", false), address("Own", true)],
                Some("Own"),
            ),
            (
                vec![address(" ", true), address("Alias", false)],
                Some("Alias"),
            ),
            (
                vec![r#"{"sendAsEmail":"a@example.com","isPrimary":true}"#.to_owned()],
                None,
            ),
            (vec![], None),
        ] {
            let server = MockServer::start().await;
            let body = format!(r#"{{"sendAs":[{}]}}"#, addresses.join(","));
            mount(&server, "GET", "/me/settings/sendAs", 200, &body).await;
            let found = api_for(&server)
                .signature(AccountId::new(1), tokens())
                .await;
            assert_eq!(found, Ok(expected.map(str::to_owned)));
        }
    }

    fn tokens() -> Arc<FakeTokens> {
        Arc::new(FakeTokens::default())
    }

    #[tokio::test]
    async fn a_message_is_converted_for_storage() {
        let server = MockServer::start().await;
        mount(
            &server,
            "GET",
            "/me/messages/m1",
            200,
            r#"{"id":"m1","threadId":"t1","labelIds":["INBOX"],
                "snippet":"Tom &amp; Ann&#39;s &lt;3 &amp;lt;","internalDate":"1765843200000",
                "sizeEstimate":2048,"payload":{"mimeType":"multipart/mixed","headers":[
                    {"name":"From","value":"Bob <bob@example.com>"},
                    {"name":"Cc","value":"cy@example.com"},
                    {"name":"Message-Id","value":"<m1@example.com>"},
                    {"name":"Date","value":"Thu, 1 Jan 1970 00:00:00 +0000"}]}}"#,
        )
        .await;

        let messages = api_for(&server)
            .fetch_messages(AccountId::new(1), tokens(), vec!["m1".to_owned()])
            .await
            .unwrap();

        assert_eq!(
            messages,
            [NewMessage {
                remote_id: "m1".to_owned(),
                thread_remote_id: "t1".to_owned(),
                from_addr: "Bob <bob@example.com>".to_owned(),
                to_addrs: String::new(),
                subject: String::new(),
                date: Timestamp::from_millis(1_765_843_200_000),
                snippet: "Tom & Ann's <3 &lt;".to_owned(),
                size: 2048,
                label_remote_ids: vec!["INBOX".to_owned()],
                reply_headers: ReplyHeaders {
                    cc_addrs: "cy@example.com".to_owned(),
                    reply_to: String::new(),
                    message_id: "<m1@example.com>".to_owned(),
                    references: String::new(),
                },
                has_attachments: true,
            }]
        );
    }

    #[tokio::test]
    async fn filters_become_gmail_queries() {
        let server = MockServer::start().await;
        for (param, value, id) in [("labelIds", "INBOX", "a"), ("q", "newer_than:90d", "b")] {
            let body = format!(r#"{{"messages":[{{"id":"{id}","threadId":"t"}}]}}"#);
            Mock::given(path("/me/messages"))
                .and(query_param(param, value))
                .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
                .mount(&server)
                .await;
        }
        let list = |label, max_age_days| {
            let filter = MessageFilter {
                label,
                max_age_days,
                limit: 100,
            };
            api_for(&server).list_messages(AccountId::new(1), tokens(), filter)
        };
        assert_eq!(
            list(Some(SystemLabel::Inbox), None).await,
            Ok(vec!["a".to_owned()])
        );
        assert_eq!(list(None, Some(90)).await, Ok(vec!["b".to_owned()]));
    }

    #[tokio::test]
    async fn older_mail_is_asked_for_from_the_second_of_the_oldest() {
        let server = MockServer::start().await;
        for (q, id) in [(None, "newest"), (Some("before:1765843201"), "older")] {
            let body = format!(r#"{{"messages":[{{"id":"{id}","threadId":"t"}}]}}"#);
            let mock = Mock::given(path("/me/messages")).and(query_param("labelIds", "Label_7"));
            let mock = match q {
                Some(q) => mock.and(query_param("q", q)),
                None => mock.and(query_param_is_missing("q")),
            };
            mock.respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
                .mount(&server)
                .await;
        }
        let list = |before| {
            let label = "Label_7".to_owned();
            api_for(&server).list_older(AccountId::new(1), tokens(), label, before, 100)
        };
        assert_eq!(list(None).await, Ok(vec!["newest".to_owned()]));
        let oldest = Timestamp::from_millis(1_765_843_200_500);
        assert_eq!(list(Some(oldest)).await, Ok(vec!["older".to_owned()]));
    }

    #[tokio::test]
    async fn history_is_reduced_to_one_change_per_message() {
        let server = MockServer::start().await;
        mount(
            &server,
            "GET",
            "/me/history",
            200,
            r#"{"historyId":"20","history":[
                {"messagesAdded":[{"message":{"id":"new","threadId":"t"}},
                                  {"message":{"id":"brief","threadId":"t"}}]},
                {"labelsRemoved":[{"message":{"id":"new","threadId":"t"},"labelIds":["UNREAD"]},
                                  {"message":{"id":"read","threadId":"t"},"labelIds":["UNREAD"]}]},
                {"labelsAdded":[{"message":{"id":"read","threadId":"t"},"labelIds":["STARRED"]},
                                {"message":{"id":"back","threadId":"t"},"labelIds":["INBOX"]}]},
                {"messagesDeleted":[{"message":{"id":"brief","threadId":"t"}}]}]}"#,
        )
        .await;
        let changes = api_for(&server)
            .changes_since(AccountId::new(1), tokens(), "10".to_owned())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(changes.added, ["new", "back"]);
        assert_eq!(changes.relabelled, ["read"]);
        assert_eq!(changes.deleted, ["brief"]);
        assert_eq!(changes.history_id, "20");
    }

    #[tokio::test]
    async fn an_expired_cursor_has_no_changes_to_give() {
        let server = MockServer::start().await;
        let changes = api_for(&server).changes_since(AccountId::new(1), tokens(), "1".to_owned());
        assert_eq!(changes.await, Ok(None));
    }

    #[tokio::test]
    async fn a_body_is_read_from_the_raw_message() {
        let server = MockServer::start().await;
        // "Subject: Hi\r\n\r\nHello?>" encodes to the URL-safe alphabet.
        Mock::given(path("/me/messages/m1"))
            .and(query_param("format", "raw"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                r#"{"id":"m1","raw":"U3ViamVjdDogSGkNCg0KSGVsbG8_Pg=="}"#,
                "application/json",
            ))
            .mount(&server)
            .await;
        let fetch = |id: &str| api_for(&server).fetch_body(AccountId::new(1), tokens(), id.into());
        assert_eq!(fetch("m1").await.unwrap().unwrap().text, "Hello?>");
        assert_eq!(fetch("gone").await, Ok(None));
    }

    #[tokio::test]
    async fn files_are_read_from_the_raw_message() {
        let server = MockServer::start().await;
        // "Content-Type: image/png\r\n\r\nPNG", which is one file and no text.
        Mock::given(path("/me/messages/m1"))
            .and(query_param("format", "raw"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                r#"{"id":"m1","raw":"Q29udGVudC1UeXBlOiBpbWFnZS9wbmcNCg0KUE5H"}"#,
                "application/json",
            ))
            .mount(&server)
            .await;
        let fetch = |id: &str, position| {
            let positions = vec![position];
            api_for(&server).fetch_attachments(AccountId::new(1), tokens(), id.into(), positions)
        };
        assert_eq!(fetch("m1", 0).await, Ok(Some(vec![b"PNG".to_vec()])));
        let missing = Err(CoreError::NotFound("attachment"));
        assert_eq!(fetch("m1", 1).await, missing);
        assert_eq!(fetch("gone", 0).await, Ok(None));
    }

    #[tokio::test]
    async fn the_cursor_is_the_profiles_history_id() {
        let server = MockServer::start().await;
        mount(
            &server,
            "GET",
            "/me/profile",
            200,
            crate::test_util::GMAIL_PROFILE_RESPONSE,
        )
        .await;
        let cursor = api_for(&server).current_history_id(AccountId::new(1), tokens());
        assert_eq!(cursor.await, Ok("123456".to_owned()));
    }

    async fn send_raw(server: &MockServer, raw: &[u8], thread: Option<&str>) -> Vec<Request> {
        let thread = thread.map(str::to_owned);
        let sent = api_for(server).send_message(AccountId::new(1), tokens(), raw.to_vec(), thread);
        assert_eq!(sent.await, Ok(()));
        server.received_requests().await.unwrap()
    }

    async fn send(server: &MockServer, thread: Option<&str>) -> Vec<serde_json::Value> {
        // Encodes to text that differs between base64 and base64url.
        let requests = send_raw(server, b"\xfb\xff", thread).await;
        requests.iter().map(|r| r.body_json().unwrap()).collect()
    }

    /// The JSON and the message of an upload.
    fn upload_parts(request: &Request) -> (serde_json::Value, Vec<u8>) {
        let content_type = request.headers["content-type"].to_str().unwrap();
        let boundary = content_type
            .strip_prefix("multipart/related; boundary=")
            .unwrap();
        let head = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n");
        let between = format!("\r\n--{boundary}\r\nContent-Type: message/rfc822\r\n\r\n");
        let tail = format!("\r\n--{boundary}--\r\n");

        let rest = request.body.strip_prefix(head.as_bytes()).unwrap();
        let rest = rest.strip_suffix(tail.as_bytes()).unwrap();
        let end = rest.iter().position(|b| *b == b'\r').unwrap();
        let message = rest[end..].strip_prefix(between.as_bytes()).unwrap();
        let json = serde_json::from_slice(&rest[..end]).unwrap();
        (json, message.to_vec())
    }

    #[tokio::test]
    async fn a_big_message_is_uploaded_as_it_is() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/upload/me/messages/send"))
            .and(query_param("uploadType", "multipart"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        mount(&server, "POST", "/me/messages/send", 200, "{}").await;

        let mut raw: Vec<u8> = (0..=255).cycle().take(1_000_000).collect();
        let requests = send_raw(&server, &raw, Some("t1")).await;
        assert_eq!(requests[0].url.path(), "/me/messages/send");
        raw.extend(b"\r\n");
        let requests = send_raw(&server, &raw, Some("t\"1")).await;
        let (about, message) = upload_parts(&requests[1]);
        assert_eq!(about, serde_json::json!({"threadId": "t\"1"}));
        assert!(message == raw, "the message changed");
    }

    #[tokio::test]
    async fn a_big_reply_to_a_deleted_thread_goes_out_without_it() {
        let server = MockServer::start().await;
        Mock::given(path("/upload/me/messages/send"))
            .respond_with(ResponseTemplate::new(404))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        mount(&server, "POST", "/upload/me/messages/send", 200, "{}").await;
        let raw = vec![b'a'; 1_000_001];
        let requests = send_raw(&server, &raw, Some("t1")).await;
        assert_eq!(requests.len(), 2);
        let (about, message) = upload_parts(&requests[1]);
        assert_eq!(about, serde_json::json!({}));
        assert!(message == raw, "the message changed");
    }

    #[tokio::test]
    async fn a_message_goes_out_in_base64url_with_its_thread() {
        let server = MockServer::start().await;
        let reply = r#"{"id":"m1","threadId":"t1"}"#;
        mount(&server, "POST", "/me/messages/send", 200, reply).await;
        assert_eq!(
            send(&server, Some("t1")).await,
            [serde_json::json!({"raw": "-_8=", "threadId": "t1"})]
        );
        let sent = send(&server, None).await;
        assert_eq!(sent[1], serde_json::json!({"raw": "-_8="}));
    }

    #[tokio::test]
    async fn a_reply_to_a_deleted_thread_goes_out_without_it() {
        let server = MockServer::start().await;
        Mock::given(path("/me/messages/send"))
            .respond_with(ResponseTemplate::new(404))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let reply = r#"{"id":"m1","threadId":"t2"}"#;
        mount(&server, "POST", "/me/messages/send", 200, reply).await;
        let sent = send(&server, Some("t1")).await;
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1], serde_json::json!({"raw": "-_8="}));
    }

    #[tokio::test]
    async fn each_action_asks_gmail_for_the_right_change() {
        let cases = [
            (
                ThreadAction::Archive,
                "threads/t1/modify",
                r#"{"removeLabelIds":["INBOX"]}"#,
            ),
            (ThreadAction::Trash, "threads/t1/trash", "{}"),
            (
                ThreadAction::Restore,
                "threads/t1/modify",
                r#"{"addLabelIds":["INBOX"],"removeLabelIds":["TRASH"]}"#,
            ),
            (
                ThreadAction::Star,
                "messages/m2/modify",
                r#"{"addLabelIds":["STARRED"]}"#,
            ),
            (
                ThreadAction::Unstar,
                "threads/t1/modify",
                r#"{"removeLabelIds":["STARRED"]}"#,
            ),
            (
                ThreadAction::MarkRead,
                "threads/t1/modify",
                r#"{"removeLabelIds":["UNREAD"]}"#,
            ),
            (
                ThreadAction::MarkUnread,
                "messages/m2/modify",
                r#"{"addLabelIds":["UNREAD"]}"#,
            ),
        ];
        for (action, route, body) in cases {
            let server = MockServer::start().await;
            mount(
                &server,
                "POST",
                &format!("/me/{route}"),
                200,
                r#"{"id":"t1"}"#,
            )
            .await;
            let done = api_for(&server).change_thread(
                AccountId::new(1),
                tokens(),
                "t1".to_owned(),
                "m2".to_owned(),
                action,
            );
            assert_eq!(done.await, Ok(()), "{action:?}");
            let sent = server.received_requests().await.unwrap();
            assert_eq!(sent.len(), 1);
            assert_eq!(String::from_utf8_lossy(&sent[0].body), body);
        }
    }

    #[tokio::test]
    async fn a_label_goes_on_and_comes_off_the_whole_thread() {
        let cases = [
            (true, r#"{"addLabelIds":["Label_7"]}"#),
            (false, r#"{"removeLabelIds":["Label_7"]}"#),
        ];
        for (on, body) in cases {
            let server = MockServer::start().await;
            mount(
                &server,
                "POST",
                "/me/threads/t1/modify",
                200,
                r#"{"id":"t1"}"#,
            )
            .await;
            let done = api_for(&server).label_thread(
                AccountId::new(1),
                tokens(),
                "t1".to_owned(),
                "Label_7".to_owned(),
                on,
            );
            assert_eq!(done.await, Ok(()), "{on}");
            let sent = server.received_requests().await.unwrap();
            assert_eq!(sent.len(), 1);
            assert_eq!(String::from_utf8_lossy(&sent[0].body), body);
        }
    }

    #[tokio::test]
    async fn a_new_label_is_made_in_its_color_or_refused_when_taken() {
        let server = MockServer::start().await;
        mount(
            &server,
            "POST",
            "/me/labels",
            200,
            // As Gmail answers: without the label's type.
            r##"{"id":"Label_9","name":"Trips","labelListVisibility":"labelShow",
                "messageListVisibility":"show",
                "color":{"textColor":"#ffffff","backgroundColor":"#4a86e8"}}"##,
        )
        .await;
        let made = api_for(&server).create_label(
            AccountId::new(1),
            tokens(),
            "Trips".to_owned(),
            Some(LabelColor::PALETTE[5]),
        );
        let made = made.await.unwrap();
        assert_eq!(
            (made.remote_id.as_str(), made.kind, made.color.as_deref()),
            ("Label_9", LabelKind::User, Some("#4a86e8"))
        );
        let sent = server.received_requests().await.unwrap();
        assert_eq!(
            String::from_utf8_lossy(&sent[0].body),
            r##"{"name":"Trips","labelListVisibility":"labelShow","messageListVisibility":"show","color":{"backgroundColor":"#4a86e8","textColor":"#ffffff"}}"##
        );

        let server = MockServer::start().await;
        mount(
            &server,
            "POST",
            "/me/labels",
            409,
            r#"{"error":{"code":409}}"#,
        )
        .await;
        let taken =
            api_for(&server).create_label(AccountId::new(1), tokens(), "Trips".to_owned(), None);
        assert!(matches!(taken.await, Err(CoreError::AlreadyExists(_))));
    }

    #[tokio::test]
    async fn a_label_is_renamed_and_recolored_or_deleted() {
        let server = MockServer::start().await;
        // As Gmail answers: without the unread count.
        mount(
            &server,
            "PATCH",
            "/me/labels/Label_9",
            200,
            r##"{"id":"Label_9","name":"Bills","type":"user",
                "color":{"textColor":"#ffffff","backgroundColor":"#fb4c2f"}}"##,
        )
        .await;
        let changed = api_for(&server).update_label(
            AccountId::new(1),
            tokens(),
            "Label_9".to_owned(),
            "Bills".to_owned(),
            Some(LabelColor::PALETTE[0]),
        );
        let changed = changed.await.unwrap();
        assert_eq!(
            (changed.name.as_str(), changed.color.as_deref()),
            ("Bills", Some("#fb4c2f"))
        );
        let sent = server.received_requests().await.unwrap();
        assert_eq!(
            String::from_utf8_lossy(&sent[0].body),
            r##"{"name":"Bills","color":{"backgroundColor":"#fb4c2f","textColor":"#ffffff"}}"##,
            "where Gmail shows it stays as the user left it"
        );

        let server = MockServer::start().await;
        mount(&server, "DELETE", "/me/labels/Label_9", 204, "").await;
        let api = api_for(&server);
        api.delete_label(AccountId::new(1), tokens(), "Label_9".to_owned())
            .await
            .unwrap();
        // Already gone, as when deleted in Gmail meanwhile.
        api.delete_label(AccountId::new(1), tokens(), "Label_8".to_owned())
            .await
            .unwrap();
    }
}
