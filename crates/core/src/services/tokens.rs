//! Access tokens on demand: cached in memory, refreshed through the provider when stale.
//!
//! Access tokens never leave memory. Refresh tokens live in the secret store, and a refresh
//! token the provider rejects flips its account to `NeedsReauth`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use crate::error::{AuthError, CoreError, CoreResult};
use crate::events::{CoreEvent, EventBus};
use crate::model::{AccountId, AccountStatus, ProviderKind, Secret};
use crate::ports::{AccountRepository, SecretStore};
use crate::provider::{AccessTokens, AuthProvider, ProviderFuture};
use crate::runtime::blocking;

/// One account's cached access token. The async lock around it also makes sure only one
/// refresh per account runs at a time.
type Slot = Arc<tokio::sync::Mutex<Option<CachedToken>>>;

struct CachedToken {
    token: Secret,
    expires_at: Instant,
}

/// The in-memory access tokens of every account.
#[derive(Default)]
pub(crate) struct TokenCache {
    slots: Mutex<HashMap<AccountId, Slot>>,
}

impl TokenCache {
    fn slot(&self, account: AccountId) -> Slot {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots.entry(account).or_default().clone()
    }

    /// Drops the account's cached token, after a new sign-in or a sign-out.
    pub(crate) fn forget(&self, account: AccountId) {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots.remove(&account);
    }
}

/// Everything getting an access token needs.
#[derive(Clone)]
pub(crate) struct TokenSource {
    pub(crate) accounts: Arc<dyn AccountRepository>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) providers: Arc<HashMap<ProviderKind, Arc<dyn AuthProvider>>>,
    pub(crate) bus: EventBus,
    pub(crate) cache: Arc<TokenCache>,
}

impl TokenSource {
    /// A valid access token for the account: the cached one while it lasts, else a fresh
    /// one from the provider. Fails with `AuthError::Expired` once the account needs a new
    /// sign-in.
    pub(crate) async fn access_token(self, id: AccountId) -> CoreResult<Secret> {
        self.token_other_than(None, id).await
    }

    async fn token_other_than(self, rejected: Option<Secret>, id: AccountId) -> CoreResult<Secret> {
        let accounts = self.accounts.clone();
        let account = blocking(move || accounts.get(id))
            .await?
            .ok_or(CoreError::NotFound("account"))?;
        if account.status == AccountStatus::NeedsReauth {
            return Err(AuthError::Expired.into());
        }
        let provider = self
            .providers
            .get(&account.provider)
            .cloned()
            .ok_or(CoreError::ProviderNotConfigured(account.provider))?;

        let slot = self.cache.slot(id);
        let mut cached = slot.lock().await;
        if let Some(cached) = cached.as_ref()
            && cached.expires_at > Instant::now()
            && Some(&cached.token) != rejected.as_ref()
        {
            return Ok(cached.token.clone());
        }

        let secrets = self.secrets.clone();
        let Some(refresh_token) = blocking(move || secrets.get(id)).await? else {
            tracing::warn!(
                account = id.get(),
                "no refresh token stored for the account"
            );
            return Err(self.needs_reauth(id).await);
        };

        let grant = match provider.refresh_access_token(refresh_token).await {
            Ok(grant) => grant,
            Err(CoreError::Auth(AuthError::Expired)) => {
                tracing::info!(
                    account = id.get(),
                    "the provider rejected the refresh token"
                );
                return Err(self.needs_reauth(id).await);
            }
            // Offline and the like: the grant may still be good, so the status stays.
            Err(e) => return Err(e),
        };

        if let Some(rotated) = grant.refresh_token {
            let secrets = self.secrets.clone();
            if let Err(e) = blocking(move || secrets.put(id, &rotated)).await {
                // The access token is good either way; the old refresh token may still work.
                tracing::error!(account = id.get(), error = %e, "could not save the rotated refresh token");
            }
        }
        tracing::debug!(account = id.get(), "refreshed the access token");
        *cached = Some(CachedToken {
            token: grant.access_token.clone(),
            expires_at: grant.expires_at,
        });
        Ok(grant.access_token)
    }

    /// Marks the account as needing a new sign-in and announces it, then returns the error
    /// to hand back.
    async fn needs_reauth(&self, id: AccountId) -> CoreError {
        self.cache.forget(id);
        let accounts = self.accounts.clone();
        match blocking(move || accounts.update_status(id, AccountStatus::NeedsReauth)).await {
            Ok(()) => self.bus.emit(CoreEvent::AccountStatusChanged(
                id,
                AccountStatus::NeedsReauth,
            )),
            Err(e) => {
                tracing::error!(account = id.get(), error = %e, "could not mark the account as needing sign-in");
            }
        }
        AuthError::Expired.into()
    }
}

impl AccessTokens for TokenSource {
    fn get(&self, account: AccountId) -> ProviderFuture<Secret> {
        Box::pin(self.clone().access_token(account))
    }

    fn replace(&self, account: AccountId, rejected: Secret) -> ProviderFuture<Secret> {
        Box::pin(self.clone().token_other_than(Some(rejected), account))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures::executor::block_on;
    use futures::future::join_all;

    use super::*;
    use crate::model::{Account, NewAccount};
    use crate::provider::AccessGrant;
    use crate::services::fixture::{Fixture, outcome};

    /// Signs in through the fake provider and returns the account.
    fn signed_in(f: &Fixture, token: &str) -> Account {
        let finish = f.provider.expect_login();
        let handle = block_on(f.core.accounts().begin_login(ProviderKind::Gmail, None)).unwrap();
        finish.send(Ok(outcome("ada@example.com", token))).unwrap();
        block_on(handle.task).unwrap()
    }

    fn grant(token: &str, lasts: Duration, rotated: Option<&str>) -> AccessGrant {
        AccessGrant {
            access_token: Secret::new(token),
            expires_at: Instant::now() + lasts,
            refresh_token: rotated.map(Secret::new),
        }
    }

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn a_fresh_token_comes_from_the_stored_refresh_token() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//refresh");
        f.provider.expect_refresh(Ok(grant("ya29.a", HOUR, None)));

        let token = block_on(f.core.accounts().access_token(account.id));

        assert_eq!(token, Ok(Secret::new("ya29.a")));
        assert_eq!(f.provider.refreshed_with(), vec![Secret::new("1//refresh")]);
    }

    #[test]
    fn a_cached_token_is_reused_until_it_runs_out() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//refresh");
        f.provider.expect_refresh(Ok(grant("ya29.a", HOUR, None)));

        for _ in 0..3 {
            let token = block_on(f.core.accounts().access_token(account.id));
            assert_eq!(token, Ok(Secret::new("ya29.a")));
        }
        assert_eq!(f.provider.refreshed_with().len(), 1);
    }

    #[test]
    fn a_run_out_token_is_refreshed_again() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//refresh");
        f.provider
            .expect_refresh(Ok(grant("ya29.a", Duration::ZERO, None)));
        f.provider.expect_refresh(Ok(grant("ya29.b", HOUR, None)));

        block_on(f.core.accounts().access_token(account.id)).unwrap();
        let second = block_on(f.core.accounts().access_token(account.id));

        assert_eq!(second, Ok(Secret::new("ya29.b")));
        assert_eq!(f.provider.refreshed_with().len(), 2);
    }

    #[test]
    fn concurrent_callers_share_one_refresh() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//refresh");
        f.provider.expect_refresh(Ok(grant("ya29.a", HOUR, None)));

        let tasks: Vec<_> = (0..10)
            .map(|_| f.core.accounts().access_token(account.id))
            .collect();
        for token in block_on(join_all(tasks)) {
            assert_eq!(token, Ok(Secret::new("ya29.a")));
        }
        assert_eq!(f.provider.refreshed_with().len(), 1);
    }

    #[test]
    fn callers_with_the_same_rejected_token_share_one_refresh() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//refresh");
        f.provider.expect_refresh(Ok(grant("ya29.a", HOUR, None)));
        f.provider.expect_refresh(Ok(grant("ya29.b", HOUR, None)));

        let tokens = f.core.accounts().access_tokens();
        let results = f.core.inner.runtime.spawn(async move {
            let rejected = tokens.get(account.id).await?;
            let replaced =
                join_all((0..10).map(|_| tokens.replace(account.id, rejected.clone()))).await;
            Ok((rejected, replaced))
        });
        let (rejected, replaced) = block_on(results).unwrap();

        assert_eq!(rejected, Secret::new("ya29.a"));
        for token in replaced {
            assert_eq!(token, Ok(Secret::new("ya29.b")));
        }
        assert_eq!(f.provider.refreshed_with().len(), 2);
    }

    #[test]
    fn a_rotated_refresh_token_replaces_the_stored_one() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//old");
        f.provider
            .expect_refresh(Ok(grant("ya29.a", HOUR, Some("1//rotated"))));

        block_on(f.core.accounts().access_token(account.id)).unwrap();

        assert_eq!(
            f.secrets.get(account.id),
            Ok(Some(Secret::new("1//rotated")))
        );
    }

    #[test]
    fn a_rejected_refresh_token_flips_the_account_to_needs_reauth() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//revoked");
        let mut events = f.core.events();
        f.provider.expect_refresh(Err(AuthError::Expired.into()));

        let result = block_on(f.core.accounts().access_token(account.id));

        assert_eq!(result, Err(CoreError::Auth(AuthError::Expired)));
        let stored = f.accounts.get(account.id).unwrap().unwrap();
        assert_eq!(stored.status, AccountStatus::NeedsReauth);
        assert_eq!(
            block_on(events.recv()),
            Ok(CoreEvent::AccountStatusChanged(
                account.id,
                AccountStatus::NeedsReauth
            ))
        );

        // From then on it fails straight away, without asking the provider.
        let again = block_on(f.core.accounts().access_token(account.id));
        assert_eq!(again, Err(CoreError::Auth(AuthError::Expired)));
        assert_eq!(f.provider.refreshed_with().len(), 1);
    }

    #[test]
    fn a_network_error_leaves_the_status_alone() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//refresh");
        f.provider
            .expect_refresh(Err(CoreError::Network("offline".to_owned())));

        let result = block_on(f.core.accounts().access_token(account.id));

        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
        let stored = f.accounts.get(account.id).unwrap().unwrap();
        assert_eq!(stored.status, AccountStatus::Active);
    }

    #[test]
    fn a_missing_refresh_token_means_needs_reauth() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//refresh");
        f.secrets.delete(account.id).unwrap();

        let result = block_on(f.core.accounts().access_token(account.id));

        assert_eq!(result, Err(CoreError::Auth(AuthError::Expired)));
        let stored = f.accounts.get(account.id).unwrap().unwrap();
        assert_eq!(stored.status, AccountStatus::NeedsReauth);
    }

    #[test]
    fn signing_in_again_drops_the_cached_token_and_reactivates() {
        let f = Fixture::new();
        let account = signed_in(&f, "1//revoked");
        f.provider.expect_refresh(Err(AuthError::Expired.into()));
        let _ = block_on(f.core.accounts().access_token(account.id));

        let again = signed_in(&f, "1//new");
        f.provider.expect_refresh(Ok(grant("ya29.new", HOUR, None)));

        assert_eq!(again.id, account.id);
        assert_eq!(again.status, AccountStatus::Active);
        let token = block_on(f.core.accounts().access_token(account.id));
        assert_eq!(token, Ok(Secret::new("ya29.new")));
        assert_eq!(
            f.provider.refreshed_with().last(),
            Some(&Secret::new("1//new"))
        );
    }

    #[test]
    fn an_unknown_account_is_not_found() {
        let f = Fixture::new();
        let result = block_on(f.core.accounts().access_token(AccountId::new(99)));
        assert_eq!(result, Err(CoreError::NotFound("account")));
    }

    #[test]
    fn an_account_of_an_unconfigured_provider_is_reported() {
        let f = Fixture::without_provider();
        let account = f
            .accounts
            .insert(&NewAccount {
                status: AccountStatus::Active,
                ..outcome("ada@example.com", "").account
            })
            .unwrap();
        let result = block_on(f.core.accounts().access_token(account.id));
        assert_eq!(
            result,
            Err(CoreError::ProviderNotConfigured(ProviderKind::Gmail))
        );
    }
}
