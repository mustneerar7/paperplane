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
    AccountId, MailChanges, MessageBody, NewAccount, NewLabel, NewMessage, ProviderKind, Secret,
    SystemLabel, ThreadAction,
};

/// What provider methods return: a `Send` future that owns everything it needs.
pub type ProviderFuture<T> = Pin<Box<dyn Future<Output = CoreResult<T>> + Send + 'static>>;

/// Signs a user in to a provider and keeps their access fresh.
///
/// Providers only talk to the network. Core keeps the refresh tokens, caches access tokens
/// and decides what a failure means for the account.
pub trait AuthProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;

    /// Gets ready for a login, such as opening a loopback listener, and returns the URL to
    /// open plus the rest of the login. `login_hint` names the account when a known one
    /// signs in again.
    fn begin_login(&self, login_hint: Option<String>) -> ProviderFuture<LoginSession>;

    /// Swaps a refresh token for a fresh access token. Fails with `AuthError::Expired` when
    /// the provider no longer accepts the refresh token.
    fn refresh_access_token(&self, refresh_token: Secret) -> ProviderFuture<AccessGrant>;

    /// Revokes the grant behind a refresh token at the provider. A token the provider
    /// already forgot counts as revoked.
    fn revoke(&self, refresh_token: Secret) -> ProviderFuture<()>;
}

/// Hands access tokens to providers, so they never see a refresh token. The futures must run
/// on core's runtime.
pub trait AccessTokens: Send + Sync {
    /// Fails with `AuthError::Expired` once the account needs a new sign-in.
    fn get(&self, account: AccountId) -> ProviderFuture<Secret>;

    /// A token to use instead of one the provider rejected before it ran out. Callers that
    /// had the same token rejected share one refresh.
    fn replace(&self, account: AccountId, rejected: Secret) -> ProviderFuture<Secret>;
}

/// A fresh access token from [`AuthProvider::refresh_access_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessGrant {
    pub access_token: Secret,
    /// When to stop using the access token, with any safety margin already taken off.
    pub expires_at: Instant,
    /// A replacement refresh token, if the provider rotated it.
    pub refresh_token: Option<Secret>,
}

/// A login waiting on the user: the URL to open in the browser, and the work that finishes
/// once they are done there. Dropping it cancels the login.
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

    /// Waits for the user to finish in the browser, then completes the login.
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
}
