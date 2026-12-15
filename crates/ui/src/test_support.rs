//! Shared setup for the UI tests.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext};
use paperplane_core::test_support::{
    FakeAuthProvider, FakeMailProvider, InMemoryAccounts, InMemoryMail, InMemorySecretStore,
    InMemorySettings, InMemorySyncState,
};
use paperplane_core::{
    AccessGrant, Account, AccountId, AccountRepository, AccountStatus, Core, CoreBuilder,
    CoreError, CoreResult, CoreRuntime, LabelKind, LoginOutcome, NewAccount, NewLabel, NewMessage,
    ProviderKind, Secret, SecretStore, SettingKey, SettingsRepository, Timestamp,
};

use crate::store::{AppStore, Loadable};

pub(crate) fn memory_core() -> Core {
    core_with(InMemorySettings::new())
}

pub(crate) fn core_with(settings: impl SettingsRepository + 'static) -> Core {
    CoreBuilder::new(CoreRuntime::new().unwrap())
        .settings(Arc::new(settings))
        .accounts(Arc::new(InMemoryAccounts::new()))
        .mail(Arc::new(InMemoryMail::new()))
        .sync_state(Arc::new(InMemorySyncState::new()))
        .secrets(Arc::new(InMemorySecretStore::new()))
        .build()
        .unwrap()
}

/// A core with Gmail sign-in, answered by the returned fake.
pub(crate) fn core_with_provider() -> (Core, Arc<FakeAuthProvider>) {
    let provider = Arc::new(FakeAuthProvider::new());
    let core = CoreBuilder::new(CoreRuntime::new().unwrap())
        .settings(Arc::new(InMemorySettings::new()))
        .accounts(Arc::new(InMemoryAccounts::new()))
        .mail(Arc::new(InMemoryMail::new()))
        .sync_state(Arc::new(InMemorySyncState::new()))
        .secrets(Arc::new(InMemorySecretStore::new()))
        .auth_provider(provider.clone())
        .mail_provider(Arc::new(FakeMailProvider::new()))
        .build()
        .unwrap();
    (core, provider)
}

/// A core with a signed-in account whose inbox holds these messages, newest last, each given
/// as id, thread id and subject. The bodies are up to the test.
pub(crate) fn core_with_mail(messages: &[(&str, &str, &str)]) -> (Core, Arc<FakeMailProvider>) {
    let accounts = Arc::new(InMemoryAccounts::new());
    let account = accounts.insert(&login_outcome("ada@example.com").account);
    let secrets = Arc::new(InMemorySecretStore::new());
    secrets
        .put(account.unwrap().id, &Secret::new("refresh-token"))
        .unwrap();
    let auth = FakeAuthProvider::new();
    auth.expect_refresh(Ok(access_grant()));

    let provider = Arc::new(FakeMailProvider::new());
    let inbox = NewLabel {
        remote_id: "INBOX".to_owned(),
        name: "INBOX".to_owned(),
        kind: LabelKind::System,
        unread_count: 0,
    };
    for _ in 0..2 {
        provider.expect_labels(Ok(vec![inbox.clone()]));
    }
    provider.set_history_id("100");
    let messages = (1..)
        .zip(messages)
        .map(|(date, (id, thread, subject))| NewMessage {
            remote_id: (*id).to_owned(),
            thread_remote_id: (*thread).to_owned(),
            from_addr: "Bob <bob@example.com>".to_owned(),
            to_addrs: "ada@example.com".to_owned(),
            subject: (*subject).to_owned(),
            date: Timestamp::from_millis(date),
            snippet: String::new(),
            size: 100,
            label_remote_ids: vec!["INBOX".to_owned()],
        });
    let mut messages: Vec<_> = messages.collect();
    messages.reverse();
    provider.set_messages(messages);

    let sync_state = Arc::new(InMemorySyncState::new());
    let core = CoreBuilder::new(CoreRuntime::new().unwrap())
        .settings(Arc::new(InMemorySettings::new()))
        .accounts(accounts)
        .mail(Arc::new(InMemoryMail::with_sync_state(sync_state.clone())))
        .sync_state(sync_state)
        .secrets(secrets)
        .auth_provider(Arc::new(auth))
        .mail_provider(provider.clone())
        .build()
        .unwrap();
    (core, provider)
}

pub(crate) fn access_grant() -> AccessGrant {
    AccessGrant {
        access_token: Secret::new("access-token"),
        expires_at: Instant::now() + Duration::from_secs(3600),
        refresh_token: None,
    }
}

/// A stored Gmail account, for tests that need one without signing in.
pub(crate) fn account(email: &str) -> Account {
    Account {
        id: AccountId::new(1),
        provider: ProviderKind::Gmail,
        email: email.to_owned(),
        display_name: None,
        avatar: None,
        scopes: vec![],
        status: AccountStatus::Active,
        created_at: Timestamp::from_millis(0),
    }
}

/// What a finished Gmail sign-in for `email` hands back.
pub(crate) fn login_outcome(email: &str) -> LoginOutcome {
    LoginOutcome {
        account: NewAccount {
            provider: ProviderKind::Gmail,
            email: email.to_owned(),
            display_name: Some("Ada Lovelace".to_owned()),
            avatar: None,
            scopes: vec!["https://www.googleapis.com/auth/gmail.readonly".to_owned()],
            status: AccountStatus::Active,
        },
        refresh_token: Secret::new("refresh-token"),
    }
}

/// Waits until the app has opened `url`. The URL is opened only after core's answer comes
/// back from its threads, so this polls instead of parking once.
pub(crate) async fn wait_for_url(cx: &mut TestAppContext, url: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.opened_url().as_deref() != Some(url) {
        assert!(Instant::now() < deadline, "the app never opened {url}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs `paperplane_ui::init` around `core` and returns the store.
pub(crate) fn start(cx: &mut TestAppContext, core: Core) -> Entity<AppStore> {
    // Core answers from real tokio threads. Without this, GPUI's deterministic test
    // executor panics when a wake-up arrives that it did not schedule itself.
    cx.executor().allow_parking();
    cx.update(|cx| {
        crate::init(cx, core);
        AppStore::global(cx)
    })
}

/// Waits until the store holds `value`. `run_until_parked` alone is not enough: it does not
/// wait for answers that are still on core's threads.
pub(crate) async fn wait_for_counter(
    cx: &mut TestAppContext,
    store: &Entity<AppStore>,
    value: i64,
) {
    cx.condition(store, |store, _| store.counter() == Some(value))
        .await;
}

pub(crate) async fn wait_for_inbox(
    cx: &mut TestAppContext,
    store: &Entity<AppStore>,
    threads: usize,
) {
    cx.condition(
        store,
        |store, _| matches!(store.inbox_state(), Loadable::Ready(t) if t.len() == threads),
    )
    .await;
}

/// Settings that fail every write, and optionally every read.
pub(crate) struct FailingSettings {
    inner: InMemorySettings,
    fail_reads: bool,
}

impl FailingSettings {
    pub(crate) fn writes() -> Self {
        Self {
            inner: InMemorySettings::new(),
            fail_reads: false,
        }
    }

    pub(crate) fn reads_and_writes() -> Self {
        Self {
            inner: InMemorySettings::new(),
            fail_reads: true,
        }
    }
}

impl SettingsRepository for FailingSettings {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>> {
        if self.fail_reads {
            return Err(CoreError::Storage("test: read failed".into()));
        }
        self.inner.get(key)
    }

    fn set(&self, _key: SettingKey, _value: &str) -> CoreResult<()> {
        Err(CoreError::Storage("test: write failed".into()))
    }
}
