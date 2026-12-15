//! Shared setup for the UI tests.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Entity, TestAppContext};
use paperplane_core::test_support::{
    FakeAuthProvider, InMemoryAccounts, InMemoryMail, InMemorySecretStore, InMemorySettings,
    InMemorySyncState,
};
use paperplane_core::{
    Account, AccountId, AccountStatus, Core, CoreBuilder, CoreError, CoreResult, CoreRuntime,
    LoginOutcome, NewAccount, ProviderKind, Secret, SettingKey, SettingsRepository, Timestamp,
};

use crate::store::AppStore;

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
        .build()
        .unwrap();
    (core, provider)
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
