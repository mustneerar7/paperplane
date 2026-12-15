//! A core wired to in-memory fakes, shared by the service tests.

use std::sync::Arc;

use crate::error::{CoreError, CoreResult};
use crate::model::{AccountId, AccountStatus, NewAccount, ProviderKind, Secret};
use crate::ports::SecretStore;
use crate::provider::LoginOutcome;
use crate::test_support::{
    FakeAuthProvider, InMemoryAccounts, InMemorySecretStore, InMemorySettings,
};
use crate::{Core, CoreBuilder, CoreRuntime};

pub(crate) struct Fixture {
    pub(crate) core: Core,
    pub(crate) accounts: Arc<InMemoryAccounts>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) provider: Arc<FakeAuthProvider>,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        Self::build(Arc::new(InMemorySecretStore::new()), true)
    }

    pub(crate) fn with_secrets(secrets: Arc<dyn SecretStore>) -> Self {
        Self::build(secrets, true)
    }

    pub(crate) fn without_provider() -> Self {
        Self::build(Arc::new(InMemorySecretStore::new()), false)
    }

    fn build(secrets: Arc<dyn SecretStore>, with_provider: bool) -> Self {
        let accounts = Arc::new(InMemoryAccounts::new());
        let provider = Arc::new(FakeAuthProvider::new());
        let mut builder = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(accounts.clone())
            .secrets(secrets.clone());
        if with_provider {
            builder = builder.auth_provider(provider.clone());
        }
        Self {
            core: builder.build().unwrap(),
            accounts,
            secrets,
            provider,
        }
    }
}

pub(crate) fn outcome(email: &str, token: &str) -> LoginOutcome {
    LoginOutcome {
        account: NewAccount {
            provider: ProviderKind::Gmail,
            email: email.to_owned(),
            display_name: Some("Ada".to_owned()),
            avatar: None,
            scopes: vec!["https://www.googleapis.com/auth/gmail.readonly".to_owned()],
            status: AccountStatus::Active,
        },
        refresh_token: Secret::new(token),
    }
}

/// A secret store that fails every write.
pub(crate) struct LockedSecrets;

impl SecretStore for LockedSecrets {
    fn put(&self, _: AccountId, _: &Secret) -> CoreResult<()> {
        Err(CoreError::Secrets("the Keychain is locked".to_owned()))
    }
    fn get(&self, _: AccountId) -> CoreResult<Option<Secret>> {
        Ok(None)
    }
    fn delete(&self, _: AccountId) -> CoreResult<()> {
        Ok(())
    }
}
