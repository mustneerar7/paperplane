//! The traits each mail provider implements, so new providers fit without core changes.
//!
//! Gmail implements them in its own crate, and core only sees the traits. Methods return
//! boxed futures, so providers can be held as `Arc<dyn AuthProvider>` in core's registry.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use crate::error::CoreResult;
use crate::model::{
    AccountId, LabelColor, MailChanges, MessageBody, NewAccount, NewLabel, NewMessage,
    ProviderKind, Secret, SystemLabel, ThreadAction, Timestamp,
};

/// What provider methods return: a `Send` future that owns everything it needs.
pub type ProviderFuture<T> = Pin<Box<dyn Future<Output = CoreResult<T>> + Send + 'static>>;

pub trait AuthProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn begin_login(&self, login_hint: Option<String>) -> ProviderFuture<LoginSession>;
    fn refresh_access_token(&self, refresh_token: Secret) -> ProviderFuture<AccessGrant>;
    fn revoke(&self, refresh_token: Secret) -> ProviderFuture<()>;
}

pub trait AccessTokens: Send + Sync {
    fn get(&self, account: AccountId) -> ProviderFuture<Secret>;
    fn replace(&self, account: AccountId, rejected: Secret) -> ProviderFuture<Secret>;
}

/// A fresh access token from [`AuthProvider::refresh_access_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessGrant {
    pub access_token: Secret,
    pub expires_at: Instant,
    pub refresh_token: Option<Secret>,
}

pub struct LoginSession {
    url: String,
    outcome: ProviderFuture<LoginOutcome>,
}

impl LoginSession {
    pub fn new(
        url: impl Into<String>,
        outcome: impl Future<Output = CoreResult<LoginOutcome>> + Send + 'static,
    ) -> Self {
        Self {
            url: url.into(),
            outcome: Box::pin(outcome),
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub async fn finish(self) -> CoreResult<LoginOutcome> {
        self.outcome.await
    }

    pub(crate) fn into_parts(self) -> (String, ProviderFuture<LoginOutcome>) {
        (self.url, self.outcome)
    }
}

impl fmt::Debug for LoginSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginSession")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// A finished login: the account to store, and its refresh token for the secret store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginOutcome {
    pub account: NewAccount,
    pub refresh_token: Secret,
}

/// Which messages [`MailProvider::list_messages`] returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageFilter {
    pub label: Option<SystemLabel>,
    pub max_age_days: Option<u32>,
    pub limit: usize,
}

/// Reads and changes mail at a provider. Like [`AuthProvider`], it only talks to the network: core
/// stores what it returns.
pub trait MailProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;

    /// Every label of the account, with unread counts where the provider has them.
    fn list_labels(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Vec<NewLabel>>;

    /// The mailbox's current cursor: later changes can be asked for from here.
    fn current_history_id(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<String>;

    /// What changed since the cursor `history_id`. `None` if the provider no longer keeps
    /// changes from that far back.
    fn changes_since(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        history_id: String,
    ) -> ProviderFuture<Option<MailChanges>>;

    /// The remote ids of the messages `filter` matches, newest first.
    fn list_messages(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        filter: MessageFilter,
    ) -> ProviderFuture<Vec<String>>;

    /// The remote ids of up to `limit` messages under the label with this remote id, newest
    /// first. With `before`, only ones that arrived before then, give or take a second, so ones
    /// from that very moment may be among them.
    fn list_older(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
        before: Option<Timestamp>,
        limit: usize,
    ) -> ProviderFuture<Vec<String>>;

    /// The messages without their bodies. Ones that no longer exist are left out.
    fn fetch_messages(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_ids: Vec<String>,
    ) -> ProviderFuture<Vec<NewMessage>>;

    /// Downloads one message whole and takes its text out. `None` if it no longer exists.
    fn fetch_body(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_id: String,
    ) -> ProviderFuture<Option<MessageBody>>;

    /// Downloads the content of some of a message's files, in the order of `positions`, which
    /// are the ones in its [`MessageBody::attachments`]. `None` if the message no longer exists,
    /// and `CoreError::NotFound` if it has no file at a position.
    fn fetch_attachments(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_id: String,
        positions: Vec<u32>,
    ) -> ProviderFuture<Option<Vec<Vec<u8>>>>;

    /// The HTML of the signature the user has set up at the provider, or `None` without one.
    fn signature(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Option<String>>;

    /// Sends `raw`, a whole RFC 5322 message with its Bcc header, into the thread with this
    /// remote id if there is one. Fails with `CoreError::SendUnconfirmed` when the message may
    /// have gone out anyway, and with `AuthError::MissingScope` if the user did not allow
    /// sending.
    fn send_message(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        raw: Vec<u8>,
        thread_remote_id: Option<String>,
    ) -> ProviderFuture<()>;

    /// Does `action` to a thread. It and its newest message are named by remote id. Fails
    /// with `AuthError::MissingScope` if the user only allowed reading, and with
    /// `CoreError::NotFound` if the thread no longer exists.
    fn change_thread(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        thread: String,
        newest_message: String,
        action: ThreadAction,
    ) -> ProviderFuture<()>;

    /// Makes a label for the user, and returns it as the provider stored it. Fails with
    /// `CoreError::AlreadyExists` if the name is taken.
    fn create_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        name: String,
        color: Option<LabelColor>,
    ) -> ProviderFuture<NewLabel>;

    /// Renames the user's label with this remote id and gives it `color`, returning it as the
    /// provider stored it. Fails with `CoreError::AlreadyExists` if another label has the name.
    fn update_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
        name: String,
        color: Option<LabelColor>,
    ) -> ProviderFuture<NewLabel>;

    /// Deletes the user's label with this remote id. Its messages stay, without it. One already
    /// gone is no error.
    fn delete_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
    ) -> ProviderFuture<()>;

    /// Puts the label with this remote id on every message of a thread, or takes it off them
    /// all. Fails like [`MailProvider::change_thread`].
    fn label_thread(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        thread: String,
        label: String,
        on: bool,
    ) -> ProviderFuture<()>;
}
