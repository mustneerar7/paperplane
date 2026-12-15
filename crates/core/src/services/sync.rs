//! Keeps stored mail in step with the provider.

use std::sync::Arc;

use crate::Inner;
use crate::error::{CoreError, CoreResult};
use crate::events::{CoreEvent, EventBus};
use crate::model::AccountId;
use crate::ports::MailRepository;
use crate::provider::{AccessTokens, MailProvider};
use crate::runtime::{CoreTask, blocking};
use crate::services::AccountService;

#[derive(Debug, Clone, Copy)]
pub struct SyncService<'a> {
    inner: &'a Inner,
}

impl<'a> SyncService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// Downloads the account's labels and replaces the stored ones.
    pub fn sync_labels(&self, account: AccountId) -> CoreTask<()> {
        let accounts = self.inner.accounts.clone();
        let providers = self.inner.mail_providers.clone();
        let tokens = AccountService::new(self.inner).access_tokens();
        let mail = self.inner.mail.clone();
        let bus = self.inner.bus.clone();
        self.inner.runtime.spawn(async move {
            let kind = blocking(move || accounts.get(account))
                .await?
                .ok_or(CoreError::NotFound("account"))?
                .provider;
            let provider = providers
                .get(&kind)
                .cloned()
                .ok_or(CoreError::ProviderNotConfigured(kind))?;
            AccountSync {
                account,
                provider,
                tokens,
                mail,
                bus,
            }
            .labels()
            .await
        })
    }
}

/// Everything syncing one account needs.
struct AccountSync {
    account: AccountId,
    provider: Arc<dyn MailProvider>,
    tokens: Arc<dyn AccessTokens>,
    mail: Arc<dyn MailRepository>,
    bus: EventBus,
}

impl AccountSync {
    async fn labels(&self) -> CoreResult<()> {
        let account = self.account;
        let labels = self
            .provider
            .list_labels(account, self.tokens.clone())
            .await?;
        let (mail, bus) = (self.mail.clone(), self.bus.clone());
        // Announced from the blocking pool too, so a dropped task cannot store the labels
        // and then never say so.
        blocking(move || {
            mail.replace_labels(account, &labels)?;
            tracing::debug!(
                account = account.get(),
                labels = labels.len(),
                "synced labels"
            );
            bus.emit(CoreEvent::MailChanged(account));
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use futures::executor::block_on;

    use super::*;
    use crate::error::AuthError;
    use crate::model::{LabelKind, NewLabel, ProviderKind, Secret};
    use crate::ports::AccountRepository;
    use crate::provider::AccessGrant;
    use crate::services::fixture::{Fixture, outcome};

    fn label(remote_id: &str, name: &str, kind: LabelKind, unread_count: i64) -> NewLabel {
        NewLabel {
            remote_id: remote_id.to_owned(),
            name: name.to_owned(),
            kind,
            unread_count,
        }
    }

    fn signed_in(f: &Fixture) -> AccountId {
        let account = f
            .accounts
            .insert(&outcome("ada@example.com", "").account)
            .unwrap();
        f.secrets
            .put(account.id, &Secret::new("1//refresh"))
            .unwrap();
        f.provider.expect_refresh(Ok(AccessGrant {
            access_token: Secret::new("ya29.a"),
            expires_at: Instant::now() + Duration::from_secs(3600),
            refresh_token: None,
        }));
        account.id
    }

    fn names(f: &Fixture, account: AccountId) -> Vec<(String, i64)> {
        let labels = f.mail.list_labels(account).unwrap();
        labels
            .into_iter()
            .map(|l| (l.name, l.unread_count))
            .collect()
    }

    #[test]
    fn labels_are_stored_then_announced() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let mut events = f.core.events();
        f.mail_provider.expect_labels(Ok(vec![
            label("INBOX", "INBOX", LabelKind::System, 3),
            label("Label_7", "Receipts", LabelKind::User, 1),
        ]));

        block_on(f.core.sync().sync_labels(account)).unwrap();

        assert_eq!(
            names(&f, account),
            [("INBOX".to_owned(), 3), ("Receipts".to_owned(), 1)]
        );
        assert_eq!(block_on(events.recv()), Ok(CoreEvent::MailChanged(account)));
        assert_eq!(f.mail_provider.tokens_used(), [Secret::new("ya29.a")]);
    }

    #[test]
    fn labels_gone_from_the_provider_are_removed() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let inbox = label("INBOX", "INBOX", LabelKind::System, 0);
        f.mail_provider.expect_labels(Ok(vec![
            inbox.clone(),
            label("Label_7", "Receipts", LabelKind::User, 0),
        ]));
        f.mail_provider.expect_labels(Ok(vec![inbox]));

        block_on(f.core.sync().sync_labels(account)).unwrap();
        block_on(f.core.sync().sync_labels(account)).unwrap();

        assert_eq!(names(&f, account), [("INBOX".to_owned(), 0)]);
    }

    #[test]
    fn a_failed_download_keeps_the_stored_labels() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.mail_provider
            .expect_labels(Ok(vec![label("INBOX", "INBOX", LabelKind::System, 0)]));
        f.mail_provider
            .expect_labels(Err(CoreError::Network("offline".to_owned())));

        block_on(f.core.sync().sync_labels(account)).unwrap();
        let failed = block_on(f.core.sync().sync_labels(account));

        assert!(matches!(failed, Err(CoreError::Network(_))), "{failed:?}");
        assert_eq!(names(&f, account).len(), 1);
    }

    #[test]
    fn an_expired_sign_in_stops_the_sync() {
        let f = Fixture::new();
        let account = f
            .accounts
            .insert(&outcome("ada@example.com", "").account)
            .unwrap()
            .id;
        f.mail_provider.expect_labels(Ok(vec![]));
        assert_eq!(
            block_on(f.core.sync().sync_labels(account)),
            Err(CoreError::Auth(AuthError::Expired))
        );
    }

    #[test]
    fn unknown_accounts_and_providers_are_reported() {
        let f = Fixture::new();
        assert_eq!(
            block_on(f.core.sync().sync_labels(AccountId::new(99))),
            Err(CoreError::NotFound("account"))
        );

        let f = Fixture::without_provider();
        let account = f
            .accounts
            .insert(&outcome("ada@example.com", "").account)
            .unwrap();
        assert_eq!(
            block_on(f.core.sync().sync_labels(account.id)),
            Err(CoreError::ProviderNotConfigured(ProviderKind::Gmail))
        );
    }
}
