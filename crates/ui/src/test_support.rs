//! Shared setup for the UI tests.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Entity, Modifiers, OperatingSystem, PlatformInfo, PlatformTarget, TestAppContext,
    VisualTestContext,
};
use paperplane_core::test_support::{
    FakeAuthProvider, FakeMailProvider, InMemoryAccounts, InMemoryCompose, InMemoryMail,
    InMemorySecretStore, InMemorySettings, InMemorySyncState,
};
use paperplane_core::{
    AccessGrant, Account, AccountId, AccountRepository, AccountStatus, Core, CoreBuilder,
    CoreError, CoreResult, CoreRuntime, LabelKind, LoginOutcome, NewAccount, NewLabel, NewMessage,
    ProviderKind, ReplyHeaders, Secret, SecretStore, SettingKey, SettingsRepository, Timestamp,
};

use crate::store::{AppStore, Loadable};

pub(crate) fn memory_core() -> Core {
    core_with(InMemorySettings::new())
}

pub(crate) fn core_with(settings: impl SettingsRepository + 'static) -> Core {
    builder_with(Arc::new(settings)).build().unwrap()
}

pub(crate) fn builder_with(settings: Arc<dyn SettingsRepository>) -> CoreBuilder {
    CoreBuilder::new(CoreRuntime::new().unwrap())
        .settings(settings)
        .accounts(Arc::new(InMemoryAccounts::new()))
        .mail(Arc::new(InMemoryMail::new()))
        .compose(Arc::new(InMemoryCompose::new()))
        .sync_state(Arc::new(InMemorySyncState::new()))
        .secrets(Arc::new(InMemorySecretStore::new()))
}

/// A core with Gmail sign-in, answered by the returned fake.
pub(crate) fn core_with_provider() -> (Core, Arc<FakeAuthProvider>) {
    let provider = Arc::new(FakeAuthProvider::new());
    let core = CoreBuilder::new(CoreRuntime::new().unwrap())
        .settings(Arc::new(InMemorySettings::new()))
        .accounts(Arc::new(InMemoryAccounts::new()))
        .mail(Arc::new(InMemoryMail::new()))
        .compose(Arc::new(InMemoryCompose::new()))
        .sync_state(Arc::new(InMemorySyncState::new()))
        .secrets(Arc::new(InMemorySecretStore::new()))
        .auth_provider(provider.clone())
        .mail_provider(Arc::new(FakeMailProvider::new()))
        .build()
        .unwrap();
    (core, provider)
}

/// Core for these signed-in accounts, which all hold the same messages, given oldest first.
/// The bodies are up to the test.
pub(crate) fn core_with_mail(
    emails: &[&str],
    messages: Vec<NewMessage>,
) -> (Core, Arc<FakeMailProvider>) {
    let (core, provider) = builder_with_mail(emails, messages);
    (core.build().unwrap(), provider)
}

pub(crate) fn builder_with_mail(
    emails: &[&str],
    mut messages: Vec<NewMessage>,
) -> (CoreBuilder, Arc<FakeMailProvider>) {
    let accounts = Arc::new(InMemoryAccounts::new());
    let secrets = Arc::new(InMemorySecretStore::new());
    let auth = FakeAuthProvider::new();
    let provider = Arc::new(FakeMailProvider::new());
    let labels = [
        ("INBOX", "INBOX", LabelKind::System, 3),
        ("SENT", "SENT", LabelKind::System, 0),
        ("IMPORTANT", "IMPORTANT", LabelKind::System, 0),
        ("DRAFT", "DRAFT", LabelKind::System, 0),
        ("TRASH", "TRASH", LabelKind::System, 0),
        ("CATEGORY_SOCIAL", "CATEGORY_SOCIAL", LabelKind::System, 0),
        ("Label_7", "Receipts", LabelKind::User, 2),
    ]
    .map(|(remote_id, name, kind, unread_count)| NewLabel {
        remote_id: remote_id.to_owned(),
        name: name.to_owned(),
        kind,
        unread_count,
        color: (kind == LabelKind::User).then(|| "#16a766".to_owned()),
    });
    for email in emails {
        let account = accounts.insert(&login_outcome(email).account).unwrap();
        secrets
            .put(account.id, &Secret::new("refresh-token"))
            .unwrap();
        auth.expect_refresh(Ok(access_grant()));
        // Every sync that finds changes asks for the labels.
        for _ in 0..3 {
            provider.expect_labels(Ok(labels.to_vec()));
        }
    }
    provider.set_history_id("100");
    for (date, message) in (1..).zip(&mut messages) {
        message.date = Timestamp::from_millis(date);
    }
    messages.reverse();
    provider.set_messages(messages);

    let sync_state = Arc::new(InMemorySyncState::new());
    let core = CoreBuilder::new(CoreRuntime::new().unwrap())
        .settings(Arc::new(InMemorySettings::new()))
        .accounts(accounts)
        .mail(Arc::new(InMemoryMail::with_sync_state(sync_state.clone())))
        .compose(Arc::new(InMemoryCompose::new()))
        .sync_state(sync_state)
        .secrets(secrets)
        .auth_provider(Arc::new(auth))
        .mail_provider(provider.clone());
    (core, provider)
}

pub(crate) fn inbox_message(id: &str, thread: &str, subject: &str) -> NewMessage {
    NewMessage {
        remote_id: id.to_owned(),
        thread_remote_id: thread.to_owned(),
        from_addr: "Bob <bob@example.com>".to_owned(),
        to_addrs: "ada@example.com".to_owned(),
        subject: subject.to_owned(),
        date: Timestamp::from_millis(0),
        snippet: String::new(),
        size: 100,
        label_remote_ids: vec!["INBOX".to_owned()],
        reply_headers: ReplyHeaders::default(),
        has_attachments: false,
    }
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

/// Makes the app take `os` for the system it runs on. Call it before `start`.
pub(crate) fn run_on(os: OperatingSystem, cx: &mut TestAppContext) {
    let target = PlatformTarget::Native;
    cx.set_platform_info(PlatformInfo { os, target });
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

pub(crate) async fn wait_for_threads(
    cx: &mut TestAppContext,
    store: &Entity<AppStore>,
    threads: usize,
) {
    cx.condition(
        store,
        |store, _| matches!(store.threads_state(), Loadable::Ready(t) if t.len() == threads),
    )
    .await;
}

/// Clicks the middle of the element with this debug selector.
pub(crate) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let target = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(target.center(), Modifiers::none());
    cx.run_until_parked();
}

pub(crate) fn finish_animations(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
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
