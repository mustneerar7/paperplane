//! A core wired to in-memory fakes, shared by the service tests.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use crate::error::{CoreError, CoreResult};
use crate::model::{
    AccountId, AccountStatus, MessageBatch, NewAccount, NewMessage, ProviderKind, ReplyHeaders,
    Secret, Timestamp,
};
use crate::ports::{AccountRepository, MailRepository, SecretStore};
use crate::provider::{AccessGrant, LoginOutcome};
use crate::test_support::{
    FakeAuthProvider, FakeMailProvider, InMemoryAccounts, InMemoryCompose, InMemoryMail,
    InMemorySecretStore, InMemorySettings, InMemorySyncState,
};
use crate::{Core, CoreBuilder, CoreRuntime};

pub(crate) struct Fixture {
    pub(crate) core: Core,
    pub(crate) accounts: Arc<InMemoryAccounts>,
    pub(crate) mail: Arc<InMemoryMail>,
    pub(crate) compose: Arc<InMemoryCompose>,
    pub(crate) sync_state: Arc<InMemorySyncState>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) provider: Arc<FakeAuthProvider>,
    pub(crate) mail_provider: Arc<FakeMailProvider>,
    /// Where opened files go.
    pub(crate) folder: TempDir,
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
        let sync_state = Arc::new(InMemorySyncState::new());
        let mail = Arc::new(InMemoryMail::with_sync_state(sync_state.clone()));
        let compose = Arc::new(InMemoryCompose::new());
        let provider = Arc::new(FakeAuthProvider::new());
        let mail_provider = Arc::new(FakeMailProvider::new());
        let folder = tempfile::tempdir().unwrap();
        let mut builder = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(accounts.clone())
            .mail(mail.clone())
            .compose(compose.clone())
            .sync_state(sync_state.clone())
            .secrets(secrets.clone())
            .opened_files(folder.path().join("opened"));
        if with_provider {
            builder = builder
                .auth_provider(provider.clone())
                .mail_provider(mail_provider.clone());
        }
        Self {
            core: builder.build().unwrap(),
            accounts,
            mail,
            compose,
            sync_state,
            secrets,
            provider,
            mail_provider,
            folder,
        }
    }
}

impl Fixture {
    /// Puts messages straight into storage, as an earlier sync would have.
    pub(crate) fn store(&self, account: AccountId, messages: Vec<NewMessage>) {
        let batch = MessageBatch {
            messages,
            history_id: None,
        };
        self.mail.upsert_messages(account, &batch).unwrap();
    }
}

/// A stored account whose next access token is ready.
pub(crate) fn signed_in(f: &Fixture) -> AccountId {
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

/// `count` messages, newest first, of which every other one is in the inbox.
pub(crate) fn mailbox(count: usize) -> Vec<NewMessage> {
    (0..count)
        .map(|i| NewMessage {
            remote_id: format!("m{i}"),
            thread_remote_id: format!("t{i}"),
            from_addr: "bob@example.com".to_owned(),
            to_addrs: "ada@example.com".to_owned(),
            subject: format!("subject {i}"),
            date: Timestamp::from_millis(1_000_000 - i64::try_from(i).unwrap()),
            snippet: String::new(),
            size: 1,
            label_remote_ids: if i % 2 == 0 {
                vec!["INBOX".to_owned()]
            } else {
                vec![]
            },
            reply_headers: ReplyHeaders::default(),
            has_attachments: false,
        })
        .collect()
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
