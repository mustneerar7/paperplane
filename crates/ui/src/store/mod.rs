//! `AppStore`, the app-wide UI state, with its global handle and events.
//!
//! Rule: only `apply_*` methods change fields, so every state change is easy to find.

mod mail;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Task, WindowId};
use paperplane_core::{
    Account, AccountId, AccountStatus, Answer, Appearance, CarriedFiles, Contact, Core, CoreError,
    CoreEvent, CoreResult, CoreTask, Draft, DraftAttachment, DraftAttachmentId, DraftId,
    MessageAttachment, MessageBody, MessageId, MessageKind, ProviderKind, ReplyKind, RichDoc,
    SavedDraft, SignOutOutcome, Signature, SignatureId, StagedUpdate, Thread, ThreadId,
    UpdateState,
};

use self::mail::MailState;
pub(crate) use self::mail::SyncProblem;
use crate::bridge;
use crate::dates;

/// Shown after a sign-out that could not reach Google to revoke access.
pub(crate) const OFFLINE_SIGN_OUT: &str = "Signed out of Paperplane, but Google could not be \
    reached. To remove its access too, visit myaccount.google.com/permissions.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Loadable<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// Where a sign-in is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LoginState {
    Idle,
    /// The consent page is open in the browser.
    WaitingForBrowser,
    Failed(String),
}

/// How an account's latest sync is going.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SyncStatus {
    running: bool,
    /// Kept while the next try runs, until one works.
    error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StoreEvent {
    Error(String),
    /// Something the user should know that is not a failure.
    Notice(String),
    /// Stored mail changed, for views that loaded some of it themselves.
    MailChanged,
}

pub(crate) struct AppStore {
    core: Core,
    accounts: Loadable<Vec<Account>>,
    mail: MailState,
    shows_previews: bool,
    labels_expanded: bool,
    /// None until they are loaded.
    signatures: Option<Vec<Signature>>,
    /// The signatures being saved, each with its newer name and body if it changed again
    /// meanwhile. Saving one at a time keeps an older text from landing last.
    signature_saves: HashMap<SignatureId, Option<(String, RichDoc)>>,
    sync: HashMap<AccountId, SyncStatus>,
    read_only: HashSet<AccountId>,
    active_window: Option<WindowId>,
    update: UpdateState,
    automatic_updates: bool,
    login: LoginState,
    /// The running sign-in. Dropping it cancels the sign-in, down to core's loopback.
    login_task: Option<Task<()>>,
    _events: Task<()>,
}

impl EventEmitter<StoreEvent> for AppStore {}

// Blocks on one settings read, or the list would jump once the answer came.
fn saved_shows_previews(core: &Core) -> bool {
    futures::executor::block_on(core.preferences().shows_previews()).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read whether to show previews; showing them");
        true
    })
}

// Blocks for the same reason, so the sidebar does not fold up after it is drawn.
fn saved_labels_expanded(core: &Core) -> bool {
    futures::executor::block_on(core.preferences().labels_expanded()).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read whether labels are expanded; expanding them");
        true
    })
}

/// The app-wide handle to the store. It wraps the entity, not the struct, so views can
/// `observe` and `subscribe` to it; `observe_global` would fire on any write and could not
/// carry typed events.
struct GlobalAppStore(Entity<AppStore>);

impl Global for GlobalAppStore {}

impl AppStore {
    /// Creates the store once and installs it as the app-wide global.
    pub(crate) fn init(core: Core, cx: &mut App) -> Entity<Self> {
        let store = cx.new(|cx| Self::new(core, cx));
        cx.set_global(GlobalAppStore(store.clone()));
        store
    }

    /// Drops the app-wide handle. Once the windows are gone too, GPUI frees the store and
    /// with it the UI's copy of `Core`.
    pub(crate) fn release(cx: &mut App) {
        if cx.has_global::<GlobalAppStore>() {
            cx.remove_global::<GlobalAppStore>();
        }
    }

    pub(crate) fn global(cx: &App) -> Entity<Self> {
        match cx.try_global::<GlobalAppStore>() {
            Some(global) => global.0.clone(),
            None => panic!(
                "AppStore::global called before AppStore::init; call paperplane_ui::init first"
            ),
        }
    }

    pub(crate) fn new(core: Core, cx: &mut Context<Self>) -> Self {
        // Subscribe before the first load, so no change can slip in between.
        let events = bridge::pump_events(cx, core.events());
        core.sync().start();
        core.updates().start();
        let shows_previews = saved_shows_previews(&core);
        let labels_expanded = saved_labels_expanded(&core);
        let mut store = Self {
            core,
            accounts: Loadable::Loading,
            mail: MailState::new(None),
            shows_previews,
            labels_expanded,
            signatures: None,
            signature_saves: HashMap::new(),
            sync: HashMap::new(),
            read_only: HashSet::new(),
            active_window: None,
            update: UpdateState::Off,
            automatic_updates: true,
            login: LoginState::Idle,
            login_task: None,
            _events: events,
        };
        store.reload(cx);
        store
    }

    /// Fetches every piece of state the store holds; used at start and after a lag.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_accounts(cx);
        self.reload_mail(cx);
        self.reload_signatures(cx);
        self.reload_updates(cx);
        cx.emit(StoreEvent::MailChanged);
    }

    fn reload_signatures(&self, cx: &mut Context<Self>) {
        let load = self.core.compose().signatures();
        bridge::run_core(cx, load, Self::apply_signatures);
    }

    fn reload_updates(&mut self, cx: &mut Context<Self>) {
        self.apply_update(self.core.updates().state(), cx);
        if self.installs_updates() {
            let automatic = self.core.updates().automatic();
            bridge::run_core(cx, automatic, Self::apply_automatic_updates);
        }
    }

    fn reload_accounts(&self, cx: &mut Context<Self>) {
        bridge::run_core_with(
            cx,
            self.core.accounts().list(),
            |store, result, cx| match result {
                Ok(accounts) => store.apply_accounts(accounts, cx),
                Err(e) => store.apply_accounts_failed(e.user_message().to_owned(), cx),
            },
        )
        .detach();
    }

    pub(crate) fn version(&self) -> &str {
        self.core.version()
    }

    /// What is new in this version, in Markdown.
    pub(crate) fn release_notes(&self) -> Option<&str> {
        self.core.release_notes()
    }

    #[cfg(test)]
    pub(crate) fn core(&self) -> Core {
        self.core.clone()
    }

    pub(crate) fn update_state(&self) -> &UpdateState {
        &self.update
    }

    /// Whether the app can install an update by itself, or only say that there is one.
    pub(crate) fn installs_updates(&self) -> bool {
        self.core.updates().installs()
    }

    /// The update to install when the app quits.
    pub(crate) fn staged_update(&self) -> Option<Arc<dyn StagedUpdate>> {
        self.core.updates().staged()
    }

    pub(crate) fn check_for_updates(&self) {
        self.core.updates().check_now();
    }

    pub(crate) fn download_update(&self) {
        self.core.updates().download();
    }

    pub(crate) fn automatic_updates(&self) -> bool {
        self.automatic_updates
    }

    pub(crate) fn set_automatic_updates(&mut self, automatic: bool, cx: &mut Context<Self>) {
        self.automatic_updates = automatic;
        bridge::run_core(
            cx,
            self.core.updates().set_automatic(automatic),
            |_, (), _| {},
        );
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn load_accounts_forever(&mut self, cx: &mut Context<Self>) {
        self.accounts = Loadable::Loading;
        cx.notify();
    }

    pub(crate) fn accounts_state(&self) -> &Loadable<Vec<Account>> {
        &self.accounts
    }

    /// The signed-in accounts, or none while they are not known.
    pub(crate) fn accounts(&self) -> &[Account] {
        match &self.accounts {
            Loadable::Ready(accounts) => accounts,
            Loadable::Loading | Loadable::Failed(_) => &[],
        }
    }

    // A thread belongs to the window showing it, so these hand the answer to the caller.

    pub(crate) fn thread(&self, id: ThreadId) -> CoreTask<Option<Thread>> {
        self.core.mail().thread(id)
    }

    pub(crate) fn message_body(
        &self,
        account: AccountId,
        message: String,
    ) -> CoreTask<MessageBody> {
        self.core.mail().body(account, message)
    }

    /// The files of a message whose body came without a list of them.
    pub(crate) fn message_files(
        &self,
        account: AccountId,
        message: String,
    ) -> CoreTask<Vec<MessageAttachment>> {
        self.core.mail().attachments(account, message)
    }

    /// Answers with a copy that another app can open.
    pub(crate) fn open_file(
        &self,
        account: AccountId,
        message: String,
        position: u32,
    ) -> CoreTask<PathBuf> {
        self.core.mail().open_attachment(account, message, position)
    }

    pub(crate) fn save_file(
        &self,
        account: AccountId,
        message: String,
        position: u32,
        path: PathBuf,
    ) -> CoreTask<()> {
        let mail = self.core.mail();
        mail.save_attachment_as(account, message, position, path)
    }

    pub(crate) fn save_files(
        &self,
        account: AccountId,
        message: String,
        positions: Vec<u32>,
        folder: PathBuf,
    ) -> CoreTask<Vec<PathBuf>> {
        let mail = self.core.mail();
        mail.save_attachments(account, message, positions, folder)
    }

    /// Up to `limit` people the account has mail with who match what the user typed.
    pub(crate) fn contacts(
        &self,
        account: AccountId,
        query: String,
        limit: u32,
    ) -> CoreTask<Vec<Contact>> {
        self.core.compose().contacts(account, query, limit)
    }

    /// Stores a draft under `id`, or as a new one for `None`, and answers with its id.
    pub(crate) fn save_draft(&self, id: Option<DraftId>, draft: Draft) -> CoreTask<DraftId> {
        self.core.compose().save_draft(id, draft)
    }

    pub(crate) fn draft(&self, id: DraftId) -> CoreTask<Option<SavedDraft>> {
        self.core.compose().draft(id)
    }

    pub(crate) fn delete_draft(&self, id: DraftId) -> CoreTask<()> {
        self.core.compose().discard_draft(id)
    }

    /// Puts a copy of the file on a stored draft.
    pub(crate) fn attach(&self, draft: DraftId, path: PathBuf) -> CoreTask<DraftAttachment> {
        self.core.compose().attach(draft, path)
    }

    pub(crate) fn detach(&self, id: DraftAttachmentId) -> CoreTask<()> {
        self.core.compose().detach(id)
    }

    pub(crate) fn send_draft(&self, id: DraftId) -> CoreTask<()> {
        self.core.compose().send(id)
    }

    /// Puts copies of a received message's files on a stored draft, all of them or none.
    pub(crate) fn attach_from_message(
        &self,
        draft: DraftId,
        carried: CarriedFiles,
    ) -> CoreTask<Vec<DraftAttachment>> {
        self.core.compose().attach_from_message(draft, carried)
    }

    /// A draft that answers the message, or the thread's newest one for `None`.
    pub(crate) fn reply_draft(
        &self,
        thread: ThreadId,
        message: Option<MessageId>,
        kind: ReplyKind,
    ) -> CoreTask<Answer> {
        self.core
            .compose()
            .reply(thread, message, kind, dates::full)
    }

    /// Every account's signatures, or `None` until they are loaded.
    pub(crate) fn signatures(&self) -> Option<&[Signature]> {
        self.signatures.as_deref()
    }

    /// The new signature shows up in `signatures` a moment after the answer, or before it.
    pub(crate) fn add_signature(
        &self,
        account: AccountId,
        name: String,
        body: RichDoc,
    ) -> CoreTask<SignatureId> {
        self.core.compose().add_signature(account, name, body)
    }

    /// The HTML of the signature the account has in Gmail.
    pub(crate) fn provider_signature(&self, account: AccountId) -> CoreTask<Option<String>> {
        self.core.compose().provider_signature(account)
    }

    pub(crate) fn login_state(&self) -> &LoginState {
        &self.login
    }

    #[cfg(test)]
    pub(crate) fn is_foreground(&self) -> bool {
        self.active_window.is_some()
    }

    /// Whether Gmail sign-in is set up, so the view can offer it or say how to set it up.
    pub(crate) fn gmail_configured(&self) -> bool {
        self.core.accounts().is_configured(ProviderKind::Gmail)
    }

    // Commands send the request and leave state alone until core answers.

    /// Checks every account that is signed in for new mail.
    pub(crate) fn refresh(&self) {
        self.core.sync().refresh();
    }

    /// Mail is checked more often while one of the app's windows is active.
    pub(crate) fn set_window_active(&mut self, window: WindowId, active: bool) {
        // When the user switches windows, the new one can report before the old one.
        if active {
            self.active_window = Some(window);
        } else if self.active_window == Some(window) {
            self.active_window = None;
        }
        self.core
            .sync()
            .set_foreground(self.active_window.is_some());
        if active {
            self.core.updates().catch_up();
        }
    }

    /// Starts a Gmail sign-in, unless one is running. `login_hint` is the email of an
    /// account that needs signing in again.
    pub(crate) fn start_login(&mut self, login_hint: Option<String>, cx: &mut Context<Self>) {
        if self.login_task.is_some() {
            return;
        }
        let begin = self
            .core
            .accounts()
            .begin_login(ProviderKind::Gmail, login_hint);
        self.login = LoginState::WaitingForBrowser;
        cx.notify();

        self.login_task = Some(cx.spawn(async move |store, cx| {
            let result = match begin.await {
                Ok(login) => {
                    if store.update(cx, |_, cx| cx.open_url(&login.url)).is_err() {
                        return;
                    }
                    login.task.await
                }
                Err(e) => Err(e),
            };
            let _ = store.update(cx, |store, cx| store.apply_login_finished(result, cx));
        }));
    }

    pub(crate) fn cancel_login(&mut self, cx: &mut Context<Self>) {
        if self.login_task.take().is_some() {
            tracing::info!("sign-in cancelled");
        }
        self.login = LoginState::Idle;
        cx.notify();
    }

    pub(crate) fn shows_previews(&self) -> bool {
        self.shows_previews
    }

    pub(crate) fn set_shows_previews(&mut self, shows: bool, cx: &mut Context<Self>) {
        self.shows_previews = shows;
        bridge::run_core(
            cx,
            self.core.preferences().set_shows_previews(shows),
            |_, (), _| {},
        );
        cx.notify();
    }

    /// Whether the sidebar lists the user's own labels under their heading.
    pub(crate) fn labels_expanded(&self) -> bool {
        self.labels_expanded
    }

    pub(crate) fn set_labels_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.labels_expanded = expanded;
        bridge::run_core(
            cx,
            self.core.preferences().set_labels_expanded(expanded),
            |_, (), _| {},
        );
        cx.notify();
    }

    pub(crate) fn save_signature(
        &mut self,
        id: SignatureId,
        name: String,
        body: RichDoc,
        cx: &mut Context<Self>,
    ) {
        if let Some(next) = self.signature_saves.get_mut(&id) {
            *next = Some((name, body));
            return;
        }
        self.signature_saves.insert(id, None);
        let save = self.core.compose().update_signature(id, name, body);
        bridge::run_core_with(cx, save, move |store, result, cx| {
            store.apply_signature_saved(id, result, cx);
        })
        .detach();
    }

    pub(crate) fn set_default_signature(
        &self,
        account: AccountId,
        kind: MessageKind,
        signature: Option<SignatureId>,
        cx: &mut Context<Self>,
    ) {
        let compose = self.core.compose();
        let choice = compose.set_default_signature(account, kind, signature);
        bridge::run_core(cx, choice, |_, (), _| {});
    }

    pub(crate) fn delete_signature(&self, id: SignatureId, cx: &mut Context<Self>) {
        bridge::run_core(cx, self.core.compose().delete_signature(id), |_, (), _| {});
    }

    pub(crate) fn save_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        bridge::run_core(
            cx,
            self.core.preferences().set_appearance(appearance),
            |_, (), _| {},
        );
    }

    pub(crate) fn sign_out(&mut self, id: AccountId, cx: &mut Context<Self>) {
        // The account leaves the list through `AccountsChanged`, like any other change.
        bridge::run_core(
            cx,
            self.core.accounts().sign_out(id),
            |store, outcome: SignOutOutcome, cx| {
                if !outcome.revoked {
                    store.apply_notice(OFFLINE_SIGN_OUT.to_owned(), cx);
                }
            },
        );
    }

    pub(crate) fn apply_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::AccountsChanged => self.reload_accounts(cx),
            CoreEvent::AccountStatusChanged(id, status) => {
                self.apply_account_status(id, status, cx);
            }
            CoreEvent::MailChanged(id) => {
                if self.selected_account().is_some_and(|a| a.id == id) {
                    self.reload_mail(cx);
                }
                cx.emit(StoreEvent::MailChanged);
            }
            CoreEvent::SignaturesChanged => self.reload_signatures(cx),
            CoreEvent::DraftsChanged => self.reload_drafts(cx),
            CoreEvent::SyncStarted(id) => self.apply_sync(id, cx, |status| status.running = true),
            CoreEvent::UpdateChanged(state) => self.apply_update(state, cx),
            CoreEvent::SyncProgress { .. } | CoreEvent::CounterChanged(_) => {}
            CoreEvent::SyncFinished(id) => {
                self.apply_sync(id, cx, |status| *status = SyncStatus::default());
            }
            CoreEvent::SyncFailed(id, error) => self.apply_sync(id, cx, |status| {
                status.running = false;
                status.error = Some(error.user_message().to_owned());
            }),
        }
    }

    pub(crate) fn apply_accounts(&mut self, accounts: Vec<Account>, cx: &mut Context<Self>) {
        self.sync
            .retain(|id, _| accounts.iter().any(|a| a.id == *id));
        self.accounts = Loadable::Ready(accounts);
        self.apply_mail_account(cx);
        cx.notify();
    }

    fn apply_signatures(&mut self, signatures: Vec<Signature>, cx: &mut Context<Self>) {
        self.signatures = Some(signatures);
        cx.notify();
    }

    fn apply_update(&mut self, state: UpdateState, cx: &mut Context<Self>) {
        self.update = state;
        cx.notify();
    }

    fn apply_automatic_updates(&mut self, automatic: bool, cx: &mut Context<Self>) {
        self.automatic_updates = automatic;
        cx.notify();
    }

    fn apply_signature_saved(
        &mut self,
        id: SignatureId,
        result: CoreResult<()>,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = result {
            self.apply_error(e.user_message().to_owned(), cx);
        }
        if let Some(Some((name, body))) = self.signature_saves.remove(&id) {
            self.save_signature(id, name, body, cx);
        }
    }

    fn apply_sync(
        &mut self,
        id: AccountId,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut SyncStatus),
    ) {
        change(self.sync.entry(id).or_default());
        cx.notify();
    }

    pub(crate) fn apply_accounts_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.accounts = Loadable::Failed(message.clone());
        cx.notify();
        self.apply_error(message, cx);
    }

    pub(crate) fn apply_account_status(
        &mut self,
        id: AccountId,
        status: AccountStatus,
        cx: &mut Context<Self>,
    ) {
        if let Loadable::Ready(accounts) = &mut self.accounts
            && let Some(account) = accounts.iter_mut().find(|a| a.id == id)
        {
            account.status = status;
            cx.notify();
        }
    }

    pub(crate) fn apply_login_finished(
        &mut self,
        result: CoreResult<Account>,
        cx: &mut Context<Self>,
    ) {
        // Runs inside the login task, which has nothing left to do, so dropping it is safe.
        self.login_task = None;
        self.login = match result {
            // The new account arrives through `AccountsChanged`.
            Ok(account) => {
                self.read_only.remove(&account.id);
                LoginState::Idle
            }
            Err(CoreError::Cancelled) => LoginState::Idle,
            Err(e) => LoginState::Failed(e.user_message().to_owned()),
        };
        cx.notify();
    }

    pub(crate) fn apply_error(&mut self, message: String, cx: &mut Context<Self>) {
        tracing::warn!(%message, "core call failed");
        cx.emit(StoreEvent::Error(message));
    }

    /// Shows the error in the main window if `task` ends with one.
    pub(crate) fn show_failure(&self, task: Task<CoreResult<()>>, cx: &mut Context<Self>) {
        cx.spawn(async move |store, cx| {
            if let Err(error) = task.await {
                let message = error.user_message().to_owned();
                let _ = store.update(cx, |store, cx| store.apply_error(message, cx));
            }
        })
        .detach();
    }

    pub(crate) fn apply_notice(&mut self, message: String, cx: &mut Context<Self>) {
        cx.emit(StoreEvent::Notice(message));
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt as _;
    use gpui::TestAppContext;
    use paperplane_core::CoreError;
    use paperplane_core::test_support::FakeAuthProvider;

    use super::*;
    use crate::test_support::{
        FailingSettings, access_grant, core_with, core_with_provider, login_outcome, memory_core,
        start, wait_for_url,
    };

    fn account_count(store: &AppStore) -> Option<usize> {
        match store.accounts_state() {
            Loadable::Ready(accounts) => Some(accounts.len()),
            _ => None,
        }
    }

    async fn wait_for_accounts(cx: &mut TestAppContext, store: &Entity<AppStore>, n: usize) {
        cx.condition(store, |store, _| account_count(store) == Some(n))
            .await;
    }

    /// Signs in `email` through the fake provider and waits for the account to be listed.
    async fn sign_in(
        cx: &mut TestAppContext,
        store: &Entity<AppStore>,
        provider: &FakeAuthProvider,
        email: &str,
    ) -> Account {
        // For the sync that follows the sign-in.
        provider.expect_refresh(Ok(access_grant()));
        let finish = provider.expect_login();
        store.update(cx, |store, cx| store.start_login(None, cx));
        wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;
        finish.send(Ok(login_outcome(email))).ok().unwrap();
        cx.condition(store, |store, _| store.login_state() == &LoginState::Idle)
            .await;
        cx.condition(store, |store, _| {
            matches!(store.accounts_state(), Loadable::Ready(a) if a.iter().any(|a| a.email == email))
        })
        .await;
        store.read_with(cx, |store, _| match store.accounts_state() {
            Loadable::Ready(accounts) => {
                accounts.iter().find(|a| a.email == email).unwrap().clone()
            }
            _ => unreachable!(),
        })
    }

    #[gpui::test]
    async fn changes_made_outside_the_ui_reach_the_store(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core.clone());
        let account = sign_in(cx, &store, &provider, "ada@example.com").await;

        // Straight to core: only the event pump can tell the store.
        core.accounts().sign_out(account.id).await.unwrap();
        wait_for_accounts(cx, &store, 0).await;
    }

    #[gpui::test]
    async fn a_failed_write_reports_an_error(cx: &mut TestAppContext) {
        let store = start(cx, core_with(FailingSettings::writes()));
        let mut events = cx.events::<StoreEvent, _>(&store);
        store.update(cx, |store, cx| store.set_shows_previews(false, cx));
        let Some(StoreEvent::Error(message)) = events.next().await else {
            panic!("the store was dropped before reporting the error");
        };
        assert_eq!(message, CoreError::Storage(String::new()).user_message());
    }

    #[gpui::test]
    async fn settings_that_cannot_be_read_fall_back_to_the_defaults(cx: &mut TestAppContext) {
        let store = start(cx, core_with(FailingSettings::reads_and_writes()));
        store.read_with(cx, |store, _| assert!(store.shows_previews()));
    }

    #[gpui::test]
    async fn a_sign_in_opens_the_browser_and_lists_the_account(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        wait_for_accounts(cx, &store, 0).await;
        store.read_with(cx, |store, _| {
            assert!(store.gmail_configured());
            assert_eq!(store.login_state(), &LoginState::Idle);
        });

        let finish = provider.expect_login();
        store.update(cx, |store, cx| store.start_login(None, cx));
        store.read_with(cx, |store, _| {
            assert_eq!(store.login_state(), &LoginState::WaitingForBrowser);
        });
        wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;

        finish
            .send(Ok(login_outcome("ada@example.com")))
            .ok()
            .unwrap();
        wait_for_accounts(cx, &store, 1).await;
        cx.condition(&store, |store, _| store.login_state() == &LoginState::Idle)
            .await;
        assert_eq!(provider.login_hints(), vec![None]);
    }

    #[gpui::test]
    async fn a_second_sign_in_is_ignored_while_one_runs(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        let _finish = provider.expect_login();
        store.update(cx, |store, cx| {
            store.start_login(None, cx);
            store.start_login(Some("other@example.com".to_owned()), cx);
        });
        wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;
        assert_eq!(provider.login_hints(), vec![None]);
    }

    #[gpui::test]
    async fn cancelling_a_sign_in_stops_it_in_core(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        wait_for_accounts(cx, &store, 0).await;
        let finish = provider.expect_login();
        store.update(cx, |store, cx| store.start_login(None, cx));
        wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;

        store.update(cx, |store, cx| store.cancel_login(cx));
        store.read_with(cx, |store, _| {
            assert_eq!(store.login_state(), &LoginState::Idle);
        });
        // GPUI frees the dropped task's future on its next run, and core then drops the
        // provider's login.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !finish.is_canceled() {
            assert!(std::time::Instant::now() < deadline, "core kept the login");
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cx.run_until_parked();
        store.read_with(cx, |store, _| assert_eq!(account_count(store), Some(0)));
    }

    #[gpui::test]
    async fn a_failed_sign_in_shows_why(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        let finish = provider.expect_login();
        store.update(cx, |store, cx| store.start_login(None, cx));
        wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;

        let error = CoreError::Auth(paperplane_core::AuthError::Denied);
        let message = error.user_message().to_owned();
        finish.send(Err(error)).ok().unwrap();
        cx.condition(&store, move |store, _| {
            store.login_state() == &LoginState::Failed(message.clone())
        })
        .await;

        // Trying again works.
        let account = sign_in(cx, &store, &provider, "ada@example.com").await;
        assert_eq!(account.status, AccountStatus::Active);
    }

    #[gpui::test]
    async fn without_a_provider_sign_in_is_not_configured(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        store.read_with(cx, |store, _| assert!(!store.gmail_configured()));

        store.update(cx, |store, cx| store.start_login(None, cx));
        let message = CoreError::ProviderNotConfigured(ProviderKind::Gmail)
            .user_message()
            .to_owned();
        cx.condition(&store, move |store, _| {
            store.login_state() == &LoginState::Failed(message.clone())
        })
        .await;
    }

    #[gpui::test]
    async fn signing_out_removes_the_account(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        let account = sign_in(cx, &store, &provider, "ada@example.com").await;

        let mut events = cx.events::<StoreEvent, _>(&store);
        store.update(cx, |store, cx| store.sign_out(account.id, cx));
        wait_for_accounts(cx, &store, 0).await;
        assert_eq!(provider.revoked().len(), 1);
        cx.run_until_parked();
        // The sync after the sign-in may still be bringing mail.
        while let Some(Some(event)) = futures::FutureExt::now_or_never(events.next()) {
            assert_eq!(event, StoreEvent::MailChanged);
        }
    }

    #[gpui::test]
    async fn signing_out_offline_says_google_was_not_told(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        let account = sign_in(cx, &store, &provider, "ada@example.com").await;
        provider.expect_revoke(Err(CoreError::Network("offline".to_owned())));

        let mut events = cx.events::<StoreEvent, _>(&store);
        store.update(cx, |store, cx| store.sign_out(account.id, cx));
        let event = events.next().await;
        assert_eq!(event, Some(StoreEvent::Notice(OFFLINE_SIGN_OUT.to_owned())));
        wait_for_accounts(cx, &store, 0).await;
    }

    #[gpui::test]
    async fn a_status_change_updates_the_account_in_place(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        // The sync after the sign-in is the first to find out that Google rejects it.
        provider.expect_refresh(Err(CoreError::Auth(paperplane_core::AuthError::Expired)));
        sign_in(cx, &store, &provider, "ada@example.com").await;
        cx.condition(&store, |store, _| {
            matches!(store.accounts_state(), Loadable::Ready(a)
                if a.len() == 1 && a[0].status == AccountStatus::NeedsReauth)
        })
        .await;
    }

    #[gpui::test]
    async fn signing_in_again_passes_the_email_as_a_hint(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let store = start(cx, core);
        sign_in(cx, &store, &provider, "ada@example.com").await;

        let _finish = provider.expect_login();
        store.update(cx, |store, cx| {
            store.start_login(Some("ada@example.com".to_owned()), cx);
        });
        cx.condition(&store, |store, _| {
            store.login_state() == &LoginState::WaitingForBrowser
        })
        .await;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while provider.login_hints().len() < 2 {
            assert!(std::time::Instant::now() < deadline, "no second login");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            provider.login_hints()[1].as_deref(),
            Some("ada@example.com")
        );
    }
}
