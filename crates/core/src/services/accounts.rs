//! Signing accounts in and out through their provider, listing them, and handing out their
//! access tokens.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::Inner;
use crate::error::{CoreError, CoreResult};
use crate::events::{CoreEvent, EventBus};
use crate::model::{Account, AccountId, ProviderKind, Secret};
use crate::ports::{AccountRepository, SecretStore};
use crate::provider::{AccessTokens, AuthProvider, LoginOutcome};
use crate::received::OpenedFiles;
use crate::runtime::{self, CoreTask, blocking};
use crate::services::tokens::{TokenCache, TokenSource};

/// Accounts and their sign-in; get one from [`crate::Core::accounts`].
#[derive(Debug, Clone, Copy)]
pub struct AccountService<'a> {
    inner: &'a Inner,
}

/// A login waiting on the user.
#[derive(Debug)]
pub struct LoginHandle {
    /// The URL to open in the browser.
    pub url: String,
    /// Resolves to the saved account once the user finishes in the browser. Dropping it
    /// before then cancels the login.
    pub task: CoreTask<Account>,
}

/// How a sign-out went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignOutOutcome {
    /// Whether the provider confirmed the grant is revoked. When it is false the account is
    /// still gone from Paperplane, but the user should remove its access at the provider.
    pub revoked: bool,
}

impl<'a> AccountService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// Whether the app has a sign-in provider of this kind, so the UI can offer the button
    /// or explain the missing setup instead.
    pub fn is_configured(&self, kind: ProviderKind) -> bool {
        self.inner.providers.contains_key(&kind)
    }

    /// Every account, oldest first.
    pub fn list(&self) -> CoreTask<Vec<Account>> {
        let accounts = self.inner.accounts.clone();
        self.inner.runtime.spawn_blocking(move || accounts.list())
    }

    /// Starts signing in to `kind`. Resolves once the URL is ready to open, with a handle
    /// whose task finishes the login. `login_hint`, such as the email of an account that
    /// needs signing in again, pre-selects that account at the provider.
    ///
    /// Fails with [`CoreError::ProviderNotConfigured`] if the app has no such provider.
    pub fn begin_login(
        &self,
        kind: ProviderKind,
        login_hint: Option<String>,
    ) -> CoreTask<LoginHandle> {
        let provider = self.inner.providers.get(&kind).cloned();
        let save = SaveLogin {
            accounts: self.inner.accounts.clone(),
            secrets: self.inner.secrets.clone(),
            bus: self.inner.bus.clone(),
            lock: self.inner.login_lock.clone(),
            tokens: self.inner.tokens.clone(),
        };
        let handle = self.inner.runtime.handle().clone();

        self.inner.runtime.spawn(async move {
            let Some(provider) = provider else {
                tracing::info!(
                    ?kind,
                    "sign-in asked for, but the provider is not configured"
                );
                return Err(CoreError::ProviderNotConfigured(kind));
            };
            let (url, outcome) = provider.begin_login(login_hint).await?.into_parts();
            tracing::info!(?kind, "sign-in started, waiting for the browser");

            let task = runtime::spawn_on(&handle, async move {
                // Dropping the task stops the login anywhere up to here.
                let outcome = outcome.await?;
                // Saving runs on the blocking pool, which a dropped task cannot stop
                // halfway, so no half-saved account is ever left behind.
                blocking(move || save.run(outcome)).await
            });
            Ok(LoginHandle { url, task })
        })
    }

    /// A valid access token for the account, refreshed through its provider when the
    /// cached one has run out. Fails with `AuthError::Expired`, and marks the account
    /// `NeedsReauth`, once the provider stops accepting its refresh token.
    pub fn access_token(&self, id: AccountId) -> CoreTask<Secret> {
        let source = self.token_source();
        self.inner.runtime.spawn(source.access_token(id))
    }

    /// The same tokens as [`Self::access_token`], in the form a mail provider takes them.
    pub fn access_tokens(&self) -> Arc<dyn AccessTokens> {
        Arc::new(self.token_source())
    }

    fn token_source(&self) -> TokenSource {
        TokenSource {
            accounts: self.inner.accounts.clone(),
            secrets: self.inner.secrets.clone(),
            providers: self.inner.providers.clone(),
            bus: self.inner.bus.clone(),
            cache: self.inner.tokens.clone(),
        }
    }

    /// Revokes the account's grant at its provider, then removes its refresh token, its
    /// cached access token and the account itself. Offline, the revoke fails but the rest
    /// still happens, and the outcome says so.
    pub fn sign_out(&self, id: AccountId) -> CoreTask<SignOutOutcome> {
        let sign_out = SignOut {
            accounts: self.inner.accounts.clone(),
            secrets: self.inner.secrets.clone(),
            providers: self.inner.providers.clone(),
            bus: self.inner.bus.clone(),
            tokens: self.inner.tokens.clone(),
            opened_files: self.inner.opened_files.clone(),
        };
        let scheduler = self.inner.scheduler.clone();
        // First, or a sync could take the revoked grant for an expired sign-in.
        scheduler.stop(id);
        self.inner.runtime.spawn(async move {
            let result = sign_out.run(id).await;
            if result.is_err() {
                scheduler.review();
            }
            result
        })
    }
}

/// Everything saving a finished login needs.
struct SaveLogin {
    accounts: Arc<dyn AccountRepository>,
    secrets: Arc<dyn SecretStore>,
    bus: EventBus,
    /// Serialises saves, so two logins of one account cannot interleave their undo.
    lock: Arc<Mutex<()>>,
    tokens: Arc<TokenCache>,
}

impl SaveLogin {
    fn run(self, outcome: LoginOutcome) -> CoreResult<Account> {
        // The lock guards no data, so a poisoned lock is still safe to use.
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let previous =
            self.accounts.list()?.into_iter().find(|a| {
                a.provider == outcome.account.provider && a.email == outcome.account.email
            });

        let account = self.accounts.insert(&outcome.account)?;
        if let Err(e) = self.secrets.put(account.id, &outcome.refresh_token) {
            self.undo(&account, previous.as_ref());
            return Err(e);
        }
        // An access token cached before this sign-in belongs to the old grant.
        self.tokens.forget(account.id);

        tracing::info!(
            account = account.id.get(),
            provider = ?account.provider,
            again = previous.is_some(),
            "signed in"
        );
        self.bus.emit(CoreEvent::AccountsChanged);
        Ok(account)
    }

    /// Puts the account list back the way it was after the secret could not be saved.
    fn undo(&self, account: &Account, previous: Option<&Account>) {
        let result = match previous {
            // A new account without its token would be useless, so remove it.
            None => self.accounts.delete(account.id),
            // An account that was already there keeps working with its old token, so keep
            // it, with the status it had before this login.
            Some(previous) => self.accounts.update_status(previous.id, previous.status),
        };
        if let Err(e) = result {
            tracing::error!(
                account = account.id.get(),
                error = %e,
                "could not undo the account change after the secret store failed"
            );
        }
    }
}

/// Everything signing out needs.
struct SignOut {
    accounts: Arc<dyn AccountRepository>,
    secrets: Arc<dyn SecretStore>,
    providers: Arc<HashMap<ProviderKind, Arc<dyn AuthProvider>>>,
    bus: EventBus,
    tokens: Arc<TokenCache>,
    opened_files: Option<OpenedFiles>,
}

impl SignOut {
    async fn run(self, id: AccountId) -> CoreResult<SignOutOutcome> {
        let accounts = self.accounts.clone();
        let account = blocking(move || accounts.get(id))
            .await?
            .ok_or(CoreError::NotFound("account"))?;
        let revoked = self.revoke(id, account.provider).await;

        // The token goes first: if the account row went first and this failed, the token
        // would be left in the Keychain with no account to find it by.
        let (accounts, secrets) = (self.accounts.clone(), self.secrets.clone());
        let opened_files = self.opened_files.clone();
        blocking(move || {
            secrets.delete(id)?;
            accounts.delete(id)?;
            if let Some(opened) = opened_files {
                opened.forget(id);
            }
            Ok(())
        })
        .await?;
        self.tokens.forget(id);

        tracing::info!(account = id.get(), revoked, "signed out");
        self.bus.emit(CoreEvent::AccountsChanged);
        Ok(SignOutOutcome { revoked })
    }

    /// Revokes the grant at the provider, returning whether that is known to have worked.
    async fn revoke(&self, id: AccountId, kind: ProviderKind) -> bool {
        let secrets = self.secrets.clone();
        let refresh_token = match blocking(move || secrets.get(id)).await {
            Ok(Some(token)) => token,
            Ok(None) => {
                tracing::warn!(account = id.get(), "no refresh token to revoke");
                return false;
            }
            Err(e) => {
                tracing::warn!(account = id.get(), error = %e, "could not read the refresh token to revoke it");
                return false;
            }
        };
        let Some(provider) = self.providers.get(&kind) else {
            tracing::warn!(
                account = id.get(),
                ?kind,
                "no provider to revoke the grant with"
            );
            return false;
        };
        match provider.revoke(refresh_token).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(account = id.get(), error = %e, "could not revoke the grant, so signing out locally only");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures::FutureExt;
    use futures::executor::block_on;

    use super::*;
    use crate::error::AuthError;
    use crate::model::{AccountStatus, Secret};
    use crate::services::fixture::{Fixture, LockedSecrets, outcome};
    use crate::test_support::FakeAuthProvider;

    /// Runs a whole login that the provider finishes with `result`.
    fn sign_in(f: &Fixture, result: CoreResult<LoginOutcome>) -> CoreResult<Account> {
        let finish = f.provider.expect_login();
        let handle = block_on(f.core.accounts().begin_login(ProviderKind::Gmail, None)).unwrap();
        assert_eq!(handle.url, FakeAuthProvider::LOGIN_URL);
        finish.send(result).unwrap();
        block_on(handle.task)
    }

    #[test]
    fn a_login_saves_the_account_and_its_secret_then_announces_it() {
        let f = Fixture::new();
        let mut events = f.core.events();

        let account = sign_in(&f, Ok(outcome("ada@example.com", "1//token"))).unwrap();

        assert_eq!(account.email, "ada@example.com");
        assert_eq!(account.status, AccountStatus::Active);
        assert_eq!(
            block_on(f.core.accounts().list()),
            Ok(vec![account.clone()])
        );
        assert_eq!(f.secrets.get(account.id), Ok(Some(Secret::new("1//token"))));
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::AccountsChanged));
        assert!(events.recv().now_or_never().is_none(), "one event only");
    }

    #[test]
    fn signing_in_again_updates_the_same_account_and_secret() {
        let f = Fixture::new();
        let first = sign_in(&f, Ok(outcome("ada@example.com", "1//old"))).unwrap();
        let again = sign_in(&f, Ok(outcome("ada@example.com", "1//new"))).unwrap();

        assert_eq!(again.id, first.id);
        assert_eq!(f.accounts.list().unwrap().len(), 1);
        assert_eq!(f.secrets.get(first.id), Ok(Some(Secret::new("1//new"))));
    }

    #[test]
    fn the_login_hint_reaches_the_provider() {
        let f = Fixture::new();
        let _finish = f.provider.expect_login();
        let hint = Some("ada@example.com".to_owned());
        let _handle = block_on(
            f.core
                .accounts()
                .begin_login(ProviderKind::Gmail, hint.clone()),
        )
        .unwrap();
        assert_eq!(f.provider.login_hints(), vec![hint]);
    }

    #[test]
    fn without_the_provider_login_is_not_configured() {
        let f = Fixture::without_provider();
        assert!(!f.core.accounts().is_configured(ProviderKind::Gmail));
        let result = block_on(f.core.accounts().begin_login(ProviderKind::Gmail, None));
        assert_eq!(
            result.err(),
            Some(CoreError::ProviderNotConfigured(ProviderKind::Gmail))
        );
    }

    #[test]
    fn with_the_provider_login_is_configured() {
        assert!(
            Fixture::new()
                .core
                .accounts()
                .is_configured(ProviderKind::Gmail)
        );
    }

    #[test]
    fn a_failed_login_saves_nothing() {
        let f = Fixture::new();
        let mut events = f.core.events();
        let result = sign_in(&f, Err(AuthError::Denied.into()));
        assert_eq!(result, Err(CoreError::Auth(AuthError::Denied)));
        assert_eq!(f.accounts.list(), Ok(vec![]));
        assert!(events.recv().now_or_never().is_none());
    }

    #[test]
    fn a_secret_store_failure_removes_the_new_account() {
        let f = Fixture::with_secrets(Arc::new(LockedSecrets));
        let mut events = f.core.events();
        let result = sign_in(&f, Ok(outcome("ada@example.com", "1//token")));

        assert!(matches!(result, Err(CoreError::Secrets(_))), "{result:?}");
        assert_eq!(f.accounts.list(), Ok(vec![]));
        assert!(events.recv().now_or_never().is_none());
    }

    #[test]
    fn a_secret_store_failure_keeps_an_existing_account_as_it_was() {
        let f = Fixture::with_secrets(Arc::new(LockedSecrets));
        let mut existing = outcome("ada@example.com", "").account;
        existing.status = AccountStatus::NeedsReauth;
        let existing = f.accounts.insert(&existing).unwrap();

        assert!(sign_in(&f, Ok(outcome("ada@example.com", "1//token"))).is_err());

        let kept = f.accounts.get(existing.id).unwrap().unwrap();
        assert_eq!(kept.status, AccountStatus::NeedsReauth);
    }

    #[test]
    fn dropping_the_task_cancels_the_login() {
        let f = Fixture::new();
        let mut finish = f.provider.expect_login();
        let handle = block_on(f.core.accounts().begin_login(ProviderKind::Gmail, None)).unwrap();

        drop(handle.task);

        // The provider's half of the login is dropped too, which is what frees its port.
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), finish.cancellation()).await
        })
        .expect("the login was not cancelled");
        assert_eq!(f.accounts.list(), Ok(vec![]));
    }

    #[test]
    fn sign_out_revokes_then_removes_the_token_and_the_account() {
        let f = Fixture::new();
        let account = sign_in(&f, Ok(outcome("ada@example.com", "1//token"))).unwrap();
        let mut events = f.core.events();

        let result = block_on(f.core.accounts().sign_out(account.id));

        assert_eq!(result, Ok(SignOutOutcome { revoked: true }));
        assert_eq!(f.provider.revoked(), vec![Secret::new("1//token")]);
        assert_eq!(f.secrets.get(account.id), Ok(None));
        assert_eq!(f.accounts.list(), Ok(vec![]));
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::AccountsChanged));
    }

    #[test]
    fn sign_out_offline_still_removes_everything_locally() {
        let f = Fixture::new();
        let account = sign_in(&f, Ok(outcome("ada@example.com", "1//token"))).unwrap();
        f.provider
            .expect_revoke(Err(CoreError::Network("offline".to_owned())));

        let result = block_on(f.core.accounts().sign_out(account.id));

        assert_eq!(result, Ok(SignOutOutcome { revoked: false }));
        assert_eq!(f.secrets.get(account.id), Ok(None));
        assert_eq!(f.accounts.list(), Ok(vec![]));
    }

    #[test]
    fn sign_out_of_an_unknown_account_is_not_found() {
        let f = Fixture::new();
        let result = block_on(f.core.accounts().sign_out(AccountId::new(99)));
        assert_eq!(result, Err(CoreError::NotFound("account")));
    }

    #[test]
    fn sign_out_without_a_stored_token_still_removes_the_account() {
        let f = Fixture::new();
        let account = sign_in(&f, Ok(outcome("ada@example.com", "1//token"))).unwrap();
        f.secrets.delete(account.id).unwrap();

        let result = block_on(f.core.accounts().sign_out(account.id));

        assert_eq!(result, Ok(SignOutOutcome { revoked: false }));
        assert!(f.provider.revoked().is_empty());
        assert_eq!(f.accounts.list(), Ok(vec![]));
    }
}
