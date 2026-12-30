//! The mail being looked at: one account, one of its labels, and that label's threads or those
//! that a search found.

use std::cmp::Reverse;
use std::collections::HashMap;

use gpui::{Context, Task};
use paperplane_core::{
    Account, AccountId, AccountStatus, AuthError, CoreError, CoreResult, CoreTask, Label,
    LabelColor, LabelId, SavedDraft, SystemLabel, ThreadAction, ThreadCursor, ThreadId,
    ThreadSummary,
};

use super::{AppStore, Loadable};
use crate::bridge;
use crate::views::label_look;

const PAGE: u32 = 100;

pub(super) struct MailState {
    account: Option<AccountId>,
    labels: Loadable<Vec<Label>>,
    /// A search keeps it, to come back to.
    label: Option<LabelId>,
    /// What the search field says, while it is open.
    search: Option<String>,
    /// While the search has a query, what it found. Otherwise the label's threads.
    threads: Loadable<Vec<ThreadSummary>>,
    /// The drafts saved here, which the provider does not know about.
    drafts: Vec<SavedDraft>,
    /// Whether older threads may follow the loaded ones in storage.
    has_more: bool,
    loading_more: bool,
    /// Whether the provider may have older mail for the label than storage does.
    has_older: bool,
    fetching_older: bool,
    changing: HashMap<ThreadId, ThreadAction>,
    // The newest load of each; replacing one drops an older load that is still running.
    labels_task: Task<()>,
    threads_task: Task<()>,
    // Apart from `threads_task`, as each reload of the list replaces that.
    older_task: Task<()>,
    drafts_task: Task<()>,
}

impl MailState {
    pub(super) fn new(account: Option<AccountId>) -> Self {
        Self {
            account,
            labels: Loadable::Loading,
            label: None,
            search: None,
            threads: Loadable::Loading,
            drafts: Vec::new(),
            has_more: false,
            loading_more: false,
            has_older: true,
            fetching_older: false,
            changing: HashMap::new(),
            labels_task: Task::ready(()),
            threads_task: Task::ready(()),
            older_task: Task::ready(()),
            drafts_task: Task::ready(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SyncProblem {
    SignedOut,
    ReadOnly,
    Failed { message: String, retrying: bool },
}

impl SyncProblem {
    pub(crate) fn title(&self) -> &'static str {
        match self {
            Self::SignedOut => "Signed out",
            Self::ReadOnly => "Can't change mail",
            Self::Failed { .. } => "Can't get new mail",
        }
    }

    pub(crate) fn message(&self) -> &str {
        match self {
            Self::SignedOut => "Google signed this account out. Sign in again to get new mail.",
            Self::ReadOnly => {
                "Google only lets Paperplane read this account. Sign in again and allow it to \
                 change mail, so it can archive, delete and star."
            }
            Self::Failed { message, .. } => message,
        }
    }
}

impl AppStore {
    pub(crate) fn selected_account(&self) -> Option<&Account> {
        let Loadable::Ready(accounts) = &self.accounts else {
            return None;
        };
        accounts.iter().find(|a| Some(a.id) == self.mail.account)
    }

    /// The selected account's labels, in the order the sidebar shows them.
    pub(crate) fn labels(&self) -> &[Label] {
        match &self.mail.labels {
            Loadable::Ready(labels) => labels,
            Loadable::Loading | Loadable::Failed(_) => &[],
        }
    }

    /// The label whose threads are listed, so none while the list shows what a search found.
    pub(crate) fn selected_label(&self) -> Option<&Label> {
        self.kept_label().filter(|_| self.search_query().is_none())
    }

    fn kept_label(&self) -> Option<&Label> {
        self.labels().iter().find(|l| Some(l.id) == self.mail.label)
    }

    /// What the search field says, or none while it is closed.
    pub(crate) fn search_text(&self) -> Option<&str> {
        self.mail.search.as_deref()
    }

    /// What is searched for. An open field without a word in it leaves the label's threads.
    pub(crate) fn search_query(&self) -> Option<&str> {
        self.search_text().map(str::trim).filter(|q| !q.is_empty())
    }

    pub(crate) fn threads_state(&self) -> &Loadable<Vec<ThreadSummary>> {
        &self.mail.threads
    }

    /// The saved drafts, which go above the threads, or none when another label is selected.
    pub(crate) fn listed_drafts(&self) -> &[SavedDraft] {
        match self.selected_label().and_then(Label::system) {
            Some(SystemLabel::Draft) => &self.mail.drafts,
            _ => &[],
        }
    }

    /// Whether the selected account is being synced right now.
    pub(crate) fn is_syncing(&self) -> bool {
        let status = self.mail.account.and_then(|id| self.sync.get(&id));
        status.is_some_and(|status| status.running)
    }

    /// What keeps the selected account's mail from arriving.
    pub(crate) fn sync_problem(&self) -> Option<SyncProblem> {
        self.problem_of(self.selected_account()?)
    }

    /// The accounts that need the user's attention, and why.
    pub(crate) fn sync_problems(&self) -> Vec<(Account, SyncProblem)> {
        let Loadable::Ready(accounts) = &self.accounts else {
            return vec![];
        };
        let read_only = |a: &Account| {
            self.read_only
                .contains(&a.id)
                .then_some(SyncProblem::ReadOnly)
        };
        let with_problem =
            |a: &Account| Some((a.clone(), self.problem_of(a).or_else(|| read_only(a))?));
        accounts.iter().filter_map(with_problem).collect()
    }

    fn problem_of(&self, account: &Account) -> Option<SyncProblem> {
        if account.status == AccountStatus::NeedsReauth {
            return Some(SyncProblem::SignedOut);
        }
        let status = self.sync.get(&account.id)?;
        Some(SyncProblem::Failed {
            message: status.error.clone()?,
            retrying: status.running,
        })
    }

    pub(crate) fn has_several_accounts(&self) -> bool {
        matches!(&self.accounts, Loadable::Ready(accounts) if accounts.len() > 1)
    }

    /// Whether the selected account's latest sync is over and worked.
    #[cfg(test)]
    pub(crate) fn is_synced(&self) -> bool {
        let status = self.mail.account.and_then(|id| self.sync.get(&id));
        status.is_some_and(|status| !status.running && status.error.is_none())
    }

    pub(crate) fn select_account(&mut self, id: AccountId, cx: &mut Context<Self>) {
        if self.mail.account != Some(id) {
            self.mail = MailState::new(Some(id));
            self.reload_mail(cx);
            cx.notify();
        }
    }

    pub(crate) fn select_label(&mut self, id: LabelId, cx: &mut Context<Self>) {
        self.close_search(cx);
        if self.mail.label != Some(id) {
            self.mail.label = Some(id);
            self.list_label(cx);
        }
    }

    fn list_label(&mut self, cx: &mut Context<Self>) {
        self.mail.threads = Loadable::Loading;
        self.mail.has_older = true;
        self.mail.fetching_older = false;
        self.mail.older_task = Task::ready(());
        self.load_threads(PAGE, cx);
        cx.notify();
    }

    /// Opens the search field, which changes nothing if it is open. Returns whether there is an
    /// account to search.
    pub(crate) fn open_search(&mut self, cx: &mut Context<Self>) -> bool {
        if self.selected_account().is_none() {
            return false;
        }
        self.mail.search.get_or_insert_default();
        cx.notify();
        true
    }

    /// Lists the threads with every word of `text` in their title, or the label's without a word.
    pub(crate) fn set_search(&mut self, text: String, cx: &mut Context<Self>) {
        self.change_search(Some(text), cx);
    }

    /// Goes back to the label that was open.
    pub(crate) fn close_search(&mut self, cx: &mut Context<Self>) {
        if self.mail.search.is_some() {
            self.change_search(None, cx);
        }
    }

    fn change_search(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        let before = self.search_query().map(str::to_owned);
        self.mail.search = text;
        cx.notify();
        if self.search_query() == before.as_deref() {
            return;
        }
        if self.search_query().is_none() {
            self.list_label(cx);
            return;
        }
        // The old rows stay until the new ones come. With none to keep, the page would say that
        // nothing was found.
        if before.is_none() && matches!(&self.mail.threads, Loadable::Ready(t) if t.is_empty()) {
            self.mail.threads = Loadable::Loading;
        }
        // Or the old rows could ask for more of their own, which replaces this search.
        self.mail.has_more = false;
        self.mail.fetching_older = false;
        self.mail.older_task = Task::ready(());
        self.load_threads(PAGE, cx);
    }

    pub(crate) fn select_system_label(&mut self, label: SystemLabel, cx: &mut Context<Self>) {
        let found = self.labels().iter().find(|l| l.system() == Some(label));
        if let Some(id) = found.map(|l| l.id) {
            self.select_label(id, cx);
        }
    }

    pub(super) fn reload_mail(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.mail.account else {
            return;
        };
        let labels = self.core.mail().labels(account);
        self.mail.labels_task = bridge::run_core_with(cx, labels, Self::apply_labels);
        self.reload_threads(cx);
        self.reload_drafts(cx);
    }

    pub(super) fn reload_drafts(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.mail.account else {
            return;
        };
        let drafts = self.core.compose().drafts(account);
        self.mail.drafts_task =
            bridge::run_core_with(cx, drafts, |store: &mut Self, result, cx| match result {
                Ok(drafts) => {
                    store.mail.drafts = drafts;
                    cx.notify();
                }
                Err(e) => store.apply_error(e.user_message().to_owned(), cx),
            });
    }

    // As many threads as are loaded, so a list that was scrolled down keeps its place.
    fn reload_threads(&mut self, cx: &mut Context<Self>) {
        let loaded = match &self.mail.threads {
            Loadable::Ready(threads) => u32::try_from(threads.len()).unwrap_or(u32::MAX),
            Loadable::Loading | Loadable::Failed(_) => 0,
        };
        self.load_threads(loaded.max(PAGE), cx);
    }

    fn load_threads(&mut self, limit: u32, cx: &mut Context<Self>) {
        let Some(threads) = self.page(limit, None) else {
            return;
        };
        self.mail.loading_more = false;
        self.mail.threads_task =
            bridge::run_core_with(cx, threads, move |store: &mut Self, result, cx| {
                store.apply_threads(result, limit, cx);
            });
    }

    /// One page of what is listed: what the search finds, or the label's threads.
    fn page(
        &self,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> Option<CoreTask<Vec<ThreadSummary>>> {
        let account = self.mail.account?;
        let mail = self.core.mail();
        Some(match self.search_query() {
            Some(query) => mail.search(account, query.to_owned(), limit, before),
            None => mail.threads(account, self.mail.label?, limit, before),
        })
    }

    /// The list shows the change at once, and takes it back if it fails.
    pub(crate) fn change_thread(
        &mut self,
        id: ThreadId,
        action: ThreadAction,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.mail.account else {
            return;
        };
        if self.mail.changing.contains_key(&id) {
            return;
        }
        self.mail.changing.insert(id, action);
        self.show_changes();
        let change = self.core.mail().change(id, action);
        bridge::run_core_with(cx, change, move |store: &mut Self, result, cx| {
            store.apply_changed(account, id, result, cx);
        })
        .detach();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn is_changing(&self) -> bool {
        !self.mail.changing.is_empty()
    }

    fn show_changes(&mut self) {
        let label = self.selected_label().and_then(Label::system);
        let changing = &self.mail.changing;
        let Loadable::Ready(threads) = &mut self.mail.threads else {
            return;
        };
        threads.retain_mut(|thread| {
            let Some(action) = changing.get(&thread.id) else {
                return true;
            };
            match action {
                ThreadAction::Star => thread.starred = true,
                ThreadAction::Unstar => thread.starred = false,
                ThreadAction::MarkRead => thread.unread = false,
                ThreadAction::MarkUnread => thread.unread = true,
                ThreadAction::Archive | ThreadAction::Restore => {}
                ThreadAction::Trash => return false,
            }
            !label.is_some_and(|label| action.leaves(label))
        });
    }

    /// Makes a label in the selected account. It shows in the sidebar once stored.
    pub(crate) fn create_label(
        &self,
        name: String,
        color: Option<LabelColor>,
    ) -> Option<CoreTask<Label>> {
        let account = self.mail.account?;
        Some(self.core.mail().create_label(account, name, color))
    }

    /// Renames a label of the selected account and gives it `color`. It changes in the sidebar
    /// once stored.
    pub(crate) fn update_label(
        &self,
        label: LabelId,
        name: String,
        color: Option<LabelColor>,
    ) -> Option<CoreTask<Label>> {
        let account = self.mail.account?;
        Some(self.core.mail().update_label(account, label, name, color))
    }

    /// Gives a label of the selected account another color, showing it at once.
    pub(crate) fn recolor_label(&mut self, id: LabelId, color: LabelColor, cx: &mut Context<Self>) {
        let Loadable::Ready(labels) = &mut self.mail.labels else {
            return;
        };
        let Some(label) = labels.iter_mut().find(|l| l.id == id) else {
            return;
        };
        label.color = Some(color.background.to_owned());
        let name = label.name.clone();
        let Some(change) = self.update_label(id, name, Some(color)) else {
            return;
        };
        bridge::run_core_with(cx, change, |store: &mut Self, result, cx| {
            if let Err(error) = result {
                // Back to the color it has.
                store.reload_mail(cx);
                store.apply_error(error.user_message().to_owned(), cx);
            }
        })
        .detach();
        cx.notify();
    }

    /// Deletes a label of the selected account, going to the Inbox if it was being looked at.
    pub(crate) fn delete_label(&mut self, id: LabelId, cx: &mut Context<Self>) {
        let Some(account) = self.mail.account else {
            return;
        };
        if self.mail.label == Some(id) {
            self.select_system_label(SystemLabel::Inbox, cx);
        }
        let deletion = self.core.mail().delete_label(account, id);
        bridge::run_core_with(cx, deletion, |store: &mut Self, result, cx| {
            if let Err(error) = result {
                store.apply_error(error.user_message().to_owned(), cx);
            }
        })
        .detach();
    }

    /// Puts `label` on the thread or takes it off, showing it at once.
    pub(crate) fn label_thread(
        &mut self,
        id: ThreadId,
        label: LabelId,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.mail.account else {
            return;
        };
        let selected = self.selected_label().map(|l| l.id);
        if let Loadable::Ready(threads) = &mut self.mail.threads {
            threads.retain_mut(|thread| {
                if thread.id != id {
                    return true;
                }
                thread.labels.retain(|l| *l != label);
                if on {
                    thread.labels.push(label);
                }
                on || selected != Some(label)
            });
        }
        let change = self.core.mail().label(id, label, on);
        bridge::run_core_with(cx, change, move |store: &mut Self, result, cx| {
            if let Err(error) = result {
                store.apply_change_failed(account, error, cx);
            }
        })
        .detach();
        cx.notify();
    }

    // What worked is stored by now, and arrives through `MailChanged`.
    fn apply_changed(
        &mut self,
        account: AccountId,
        id: ThreadId,
        result: CoreResult<()>,
        cx: &mut Context<Self>,
    ) {
        self.mail.changing.remove(&id);
        cx.notify();
        if let Err(error) = result {
            self.apply_change_failed(account, error, cx);
        }
    }

    fn apply_change_failed(
        &mut self,
        account: AccountId,
        error: CoreError,
        cx: &mut Context<Self>,
    ) {
        if error == CoreError::Auth(AuthError::MissingScope) {
            self.read_only.insert(account);
        }
        self.reload_threads(cx);
        self.apply_error(error.user_message().to_owned(), cx);
    }

    pub(crate) fn can_load_more(&self) -> bool {
        let busy = self.mail.loading_more || self.mail.fetching_older;
        !busy && (self.mail.has_more || self.can_fetch_older())
    }

    // A sync may be storing older mail right now, so it goes first.
    fn can_fetch_older(&self) -> bool {
        self.mail.has_older
            && self.search_query().is_none()
            && !self.is_syncing()
            && self.sync_problem().is_none()
    }

    /// Whether older mail is being downloaded for the end of the list.
    pub(crate) fn is_fetching_older(&self) -> bool {
        self.mail.fetching_older
    }

    /// Loads the next page of the list, unless that is already under way or there is none. Once
    /// the stored mail runs out, the provider is asked for older mail.
    pub(crate) fn load_more(&mut self, cx: &mut Context<Self>) {
        let (Some(account), Some(label)) = (self.mail.account, self.mail.label) else {
            return;
        };
        let Loadable::Ready(threads) = &self.mail.threads else {
            return;
        };
        if !self.can_load_more() {
            return;
        }
        if !self.mail.has_more {
            let older = self.core.mail().fetch_older(account, label);
            self.mail.fetching_older = true;
            self.mail.older_task = bridge::run_core_with(cx, older, Self::apply_older);
            cx.notify();
            return;
        }
        let before = threads.last().map(ThreadSummary::cursor);
        let Some(page) = self.page(PAGE, before) else {
            return;
        };
        self.mail.loading_more = true;
        self.mail.threads_task = bridge::run_core_with(cx, page, Self::apply_more_threads);
    }

    // What came is stored by now. The list shows it after the last thread it has.
    fn apply_older(&mut self, result: CoreResult<bool>, cx: &mut Context<Self>) {
        self.mail.fetching_older = false;
        match result {
            Ok(more) => {
                self.mail.has_older = more;
                self.mail.has_more = true;
            }
            Err(e) => {
                // Or the list would ask again on every frame. Opening the label again retries.
                self.mail.has_older = false;
                self.apply_error(e.user_message().to_owned(), cx);
            }
        }
        cx.notify();
    }

    /// Keeps the selected account while it exists, else moves to the first one.
    pub(super) fn apply_mail_account(&mut self, cx: &mut Context<Self>) {
        if self.selected_account().is_some() {
            return;
        }
        let first = match &self.accounts {
            Loadable::Ready(accounts) => accounts.first().map(|a| a.id),
            Loadable::Loading | Loadable::Failed(_) => None,
        };
        self.mail = MailState::new(first);
        self.reload_mail(cx);
    }

    fn apply_labels(&mut self, result: CoreResult<Vec<Label>>, cx: &mut Context<Self>) {
        match result {
            Ok(mut labels) => {
                labels.sort_by_cached_key(|label| {
                    let look = label_look(label);
                    (look.rank, look.name.to_lowercase(), Reverse(label.id))
                });
                self.mail.labels = Loadable::Ready(labels);
                // At first there is no selection, and later its label can be deleted.
                if self.kept_label().is_none() {
                    self.mail.label = None;
                    self.mail.threads = Loadable::Ready(vec![]);
                    self.mail.has_more = false;
                    self.select_system_label(SystemLabel::Inbox, cx);
                }
            }
            Err(e) => {
                let message = e.user_message().to_owned();
                self.mail.labels = Loadable::Failed(message.clone());
                self.mail.threads = Loadable::Failed(message);
            }
        }
        cx.notify();
    }

    fn apply_threads(
        &mut self,
        result: CoreResult<Vec<ThreadSummary>>,
        limit: u32,
        cx: &mut Context<Self>,
    ) {
        self.mail.threads = match result {
            Ok(threads) => {
                self.mail.has_more = threads.len() >= limit as usize;
                Loadable::Ready(threads)
            }
            Err(e) => Loadable::Failed(e.user_message().to_owned()),
        };
        self.show_changes();
        cx.notify();
    }

    fn apply_more_threads(
        &mut self,
        result: CoreResult<Vec<ThreadSummary>>,
        cx: &mut Context<Self>,
    ) {
        self.mail.loading_more = false;
        match result {
            Ok(page) => {
                self.mail.has_more = page.len() >= PAGE as usize;
                if let Loadable::Ready(threads) = &mut self.mail.threads {
                    threads.extend(page);
                }
                self.show_changes();
            }
            Err(e) => {
                // Or the list would ask again on every frame.
                self.mail.has_more = false;
                self.apply_error(e.user_message().to_owned(), cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{Entity, TestAppContext};
    use paperplane_core::test_support::{FakeMailProvider, MailCall};
    use paperplane_core::{CoreError, CoreEvent, MailChanges, NewMessage, Timestamp};

    use super::*;
    use crate::test_support::{
        core_with_mail, inbox_message, memory_core, start, wait_for_threads,
    };

    fn subjects(store: &AppStore) -> Vec<String> {
        match store.threads_state() {
            Loadable::Ready(threads) => threads.iter().map(|t| t.subject.clone()).collect(),
            _ => vec![],
        }
    }

    async fn wait_for_sync(cx: &mut TestAppContext, store: &Entity<AppStore>) {
        cx.condition(store, |store, _| store.is_synced()).await;
    }

    #[gpui::test]
    async fn mail_is_synced_at_start_and_again_on_refresh(cx: &mut TestAppContext) {
        let messages = vec![
            inbox_message("m1", "t1", "Hello"),
            inbox_message("m2", "t2", "Bye"),
        ];
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        wait_for_threads(cx, &store, 2).await;
        wait_for_sync(cx, &store).await;

        provider.take_calls();
        provider.expect_changes(Some(MailChanges {
            deleted: vec!["m1".to_owned()],
            history_id: "101".to_owned(),
            ..MailChanges::default()
        }));
        store.read_with(cx, |store, _| store.refresh());
        wait_for_threads(cx, &store, 1).await;
        wait_for_sync(cx, &store).await;
        let asked = |c: &MailCall| matches!(c, MailCall::ChangesSince(_));
        assert_eq!(provider.take_calls().into_iter().filter(asked).count(), 1);
    }

    #[gpui::test]
    async fn the_inbox_is_selected_first_and_labels_list_their_own_threads(
        cx: &mut TestAppContext,
    ) {
        let mut receipt = inbox_message("m1", "t1", "Receipt");
        receipt.label_remote_ids = vec!["Label_7".to_owned()];
        let messages = vec![receipt, inbox_message("m2", "t2", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        wait_for_sync(cx, &store).await;
        wait_for_threads(cx, &store, 1).await;

        let receipts = store.read_with(cx, |store, _| {
            assert_eq!(subjects(store), ["Hello"]);
            let names: Vec<_> = store.labels().iter().map(|l| l.name.as_str()).collect();
            assert_eq!(
                names,
                ["INBOX", "IMPORTANT", "SENT", "DRAFT", "TRASH", "Receipts"]
            );
            store.labels()[5].id
        });
        store.update(cx, |store, cx| store.select_label(receipts, cx));
        wait_for_threads(cx, &store, 1).await;
        store.read_with(cx, |store, _| assert_eq!(subjects(store), ["Receipt"]));

        store.update(cx, |store, cx| {
            store.select_system_label(SystemLabel::Sent, cx);
        });
        wait_for_threads(cx, &store, 0).await;
    }

    #[gpui::test]
    async fn older_threads_load_a_page_at_a_time_and_survive_a_reload(cx: &mut TestAppContext) {
        let messages = (0..250)
            .map(|i| inbox_message(&format!("m{i}"), &format!("t{i}"), &format!("{i}")))
            .collect();
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        wait_for_sync(cx, &store).await;
        wait_for_threads(cx, &store, 100).await;

        for loaded in [200, 250] {
            store.update(cx, |store, cx| {
                store.load_more(cx);
                assert!(!store.can_load_more(), "one page at a time");
            });
            wait_for_threads(cx, &store, loaded).await;
        }
        // Gmail is asked for older mail, and has none.
        load_all(cx, &store).await;
        store.read_with(cx, |store, _| {
            let all: Vec<_> = (0..250).rev().map(|i| i.to_string()).collect();
            assert_eq!(subjects(store), all);
        });

        store.update(cx, |store, cx| store.reload_mail(cx));
        cx.run_until_parked();
        wait_for_threads(cx, &store, 250).await;
    }

    // Scrolls to the end of the list until there is no more.
    async fn load_all(cx: &mut TestAppContext, store: &Entity<AppStore>) {
        while store.read_with(cx, |store, _| store.can_load_more()) {
            store.update(cx, |store, cx| store.load_more(cx));
            let idle = |store: &AppStore| !store.mail.loading_more && !store.mail.fetching_older;
            cx.condition(store, move |store, _| idle(store)).await;
        }
    }

    #[gpui::test]
    async fn mail_older_than_the_sync_comes_from_gmail_at_the_end_of_the_list(
        cx: &mut TestAppContext,
    ) {
        let day = 24 * 60 * 60 * 1000;
        // One a day, newest first, and the sync only stores the newest 100.
        let messages = (0..250)
            .rev()
            .map(|i| NewMessage {
                date: Timestamp::from_millis(i * day),
                ..inbox_message(&format!("m{i}"), &format!("t{i}"), &format!("{i}"))
            })
            .collect();
        let (core, provider) = core_with_mail(&["ada@example.com"], vec![]);
        provider.set_messages(messages);
        provider.set_now(Timestamp::from_millis(249 * day));
        let store = start(cx, core);
        wait_for_sync(cx, &store).await;
        wait_for_threads(cx, &store, 100).await;
        provider.take_calls();

        load_all(cx, &store).await;
        store.read_with(cx, |store, _| {
            let all: Vec<_> = (0..250).rev().map(|i| i.to_string()).collect();
            assert_eq!(subjects(store), all);
        });
        let asked: Vec<_> = provider
            .take_calls()
            .into_iter()
            .filter_map(|call| match call {
                MailCall::ListOlder(label, before) => Some((label, before)),
                _ => None,
            })
            .collect();
        let at = |i| Some(Timestamp::from_millis(i * day));
        let inbox = "INBOX".to_owned();
        // Each time from the oldest one stored, which Gmail lists again.
        assert_eq!(asked, [(inbox.clone(), at(150)), (inbox, at(51))]);
    }

    #[gpui::test]
    async fn one_account_shows_at_a_time(cx: &mut TestAppContext) {
        let emails = ["ada@example.com", "bob@example.com"];
        let (core, _provider) = core_with_mail(&emails, vec![inbox_message("m1", "t1", "Hello")]);
        let store = start(cx, core);
        wait_for_threads(cx, &store, 1).await;
        let selected = |store: &AppStore| store.selected_account().unwrap().email.clone();
        store.read_with(cx, |store, _| assert_eq!(selected(store), emails[0]));

        store.update(cx, |store, cx| store.select_account(AccountId::new(2), cx));
        wait_for_threads(cx, &store, 1).await;
        store.read_with(cx, |store, _| assert_eq!(selected(store), emails[1]));

        // Signing out the one being looked at moves on to the one that is left.
        store.update(cx, |store, cx| store.sign_out(AccountId::new(2), cx));
        cx.condition(&store, move |store, _| {
            store
                .selected_account()
                .is_some_and(|a| a.email == emails[0])
        })
        .await;
        wait_for_threads(cx, &store, 1).await;
    }

    #[gpui::test]
    async fn signing_out_of_the_last_account_leaves_no_mail(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        wait_for_threads(cx, &store, 1).await;
        store.update(cx, |store, cx| store.sign_out(AccountId::new(1), cx));
        cx.condition(&store, |store, _| {
            store.selected_account().is_none() && store.labels().is_empty()
        })
        .await;
        store.read_with(cx, |store, _| {
            assert!(subjects(store).is_empty());
            assert_eq!(store.sync_problem(), None);
        });
    }

    #[gpui::test]
    async fn a_sync_problem_stays_until_a_sync_works(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let account = crate::test_support::account("ada@example.com");
        let id = account.id;
        store.update(cx, |store, cx| store.apply_accounts(vec![account], cx));
        let error = CoreError::Network("offline".to_owned());
        let problem = |retrying| {
            let message = error.user_message().to_owned();
            Some(SyncProblem::Failed { message, retrying })
        };
        for (event, syncing, expected) in [
            (CoreEvent::SyncStarted(id), true, None),
            (
                CoreEvent::SyncFailed(id, error.clone()),
                false,
                problem(false),
            ),
            (CoreEvent::SyncStarted(id), true, problem(true)),
            (CoreEvent::SyncFinished(id), false, None),
        ] {
            store.update(cx, |store, cx| store.apply_core_event(event, cx));
            store.read_with(cx, |store, _| {
                assert_eq!(store.is_syncing(), syncing);
                assert_eq!(store.sync_problem(), expected);
            });
        }
        store.update(cx, |store, cx| {
            store.apply_account_status(id, AccountStatus::NeedsReauth, cx);
            assert_eq!(store.sync_problem(), Some(SyncProblem::SignedOut));
        });
    }

    /// 250 threads "plan 0" to "plan 249", 5 more called "other", and the Inbox open.
    async fn planner(cx: &mut TestAppContext) -> (Entity<AppStore>, Arc<FakeMailProvider>) {
        let plans = (0..250).map(|i| (format!("p{i}"), format!("plan {i}")));
        let others = (0..5).map(|i| (format!("o{i}"), "other".to_owned()));
        let messages = plans
            .chain(others)
            .map(|(id, subject)| inbox_message(&id, &id, &subject))
            .collect();
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        wait_for_sync(cx, &store).await;
        wait_for_threads(cx, &store, 100).await;
        cx.run_until_parked();
        provider.take_calls();
        (store, provider)
    }

    fn search(cx: &mut TestAppContext, store: &Entity<AppStore>, text: &str) {
        store.update(cx, |store, cx| store.set_search(text.to_owned(), cx));
    }

    #[gpui::test]
    async fn a_search_takes_over_the_list_until_its_text_is_gone(cx: &mut TestAppContext) {
        let (store, _provider) = planner(cx).await;
        search(cx, &store, "249 plan");
        store.read_with(cx, |store, _| {
            assert!(store.selected_label().is_none());
            assert_eq!(subjects(store).len(), 100, "the old rows stay");
            assert!(!store.can_load_more(), "or they would replace the search");
        });
        wait_for_threads(cx, &store, 1).await;
        store.read_with(cx, |store, _| assert_eq!(subjects(store), ["plan 249"]));

        search(cx, &store, "  ");
        wait_for_threads(cx, &store, 100).await;
        store.read_with(cx, |store, _| {
            let label = store.selected_label().and_then(Label::system);
            assert_eq!(label, Some(SystemLabel::Inbox));
            assert_eq!(store.search_text(), Some("  "), "the field stays open");
            assert_eq!(subjects(store)[0], "other");
        });
    }

    #[gpui::test]
    async fn only_the_last_of_several_searches_shows(cx: &mut TestAppContext) {
        let (store, _provider) = planner(cx).await;
        store.update(cx, |store, cx| {
            for text in ["p", "plan", "nothing", "other"] {
                store.set_search(text.to_owned(), cx);
            }
        });
        wait_for_threads(cx, &store, 5).await;
        cx.run_until_parked();
        store.read_with(cx, |store, _| assert_eq!(subjects(store), ["other"; 5]));
    }

    #[gpui::test]
    async fn results_load_a_page_at_a_time_and_never_from_gmail(cx: &mut TestAppContext) {
        let (store, provider) = planner(cx).await;
        search(cx, &store, "plan");
        cx.condition(&store, |store, _| {
            subjects(store).len() == 100 && subjects(store)[0] == "plan 249"
        })
        .await;
        load_all(cx, &store).await;
        store.read_with(cx, |store, _| {
            let all: Vec<_> = (0..250).rev().map(|i| format!("plan {i}")).collect();
            assert_eq!(subjects(store), all);
        });
        let older = |c: &MailCall| matches!(c, MailCall::ListOlder(..));
        assert!(!provider.take_calls().iter().any(older));
    }

    #[gpui::test]
    async fn a_search_drops_the_older_mail_being_fetched(cx: &mut TestAppContext) {
        let (store, _provider) = planner(cx).await;
        for loaded in [200, 255] {
            store.update(cx, |store, cx| store.load_more(cx));
            wait_for_threads(cx, &store, loaded).await;
        }
        store.update(cx, |store, cx| {
            store.load_more(cx);
            assert!(store.is_fetching_older());
            store.set_search("other".to_owned(), cx);
            assert!(!store.is_fetching_older());
        });
        wait_for_threads(cx, &store, 5).await;
        cx.run_until_parked();
        store.read_with(cx, |store, _| assert!(!store.can_load_more()));
    }

    #[gpui::test]
    async fn new_mail_joins_the_results_and_the_search_goes_on(cx: &mut TestAppContext) {
        let (store, provider) = planner(cx).await;
        search(cx, &store, "other");
        wait_for_threads(cx, &store, 5).await;
        provider.expect_changes(Some(MailChanges {
            deleted: vec!["o0".to_owned()],
            history_id: "101".to_owned(),
            ..MailChanges::default()
        }));
        store.read_with(cx, |store, _| store.refresh());
        wait_for_threads(cx, &store, 4).await;
        wait_for_sync(cx, &store).await;
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            assert_eq!(store.search_query(), Some("other"));
            assert_eq!(subjects(store), ["other"; 4]);
        });
        store.update(cx, |store, cx| store.close_search(cx));
        store.read_with(cx, |store, _| {
            let label = store.selected_label().and_then(Label::system);
            assert_eq!(label, Some(SystemLabel::Inbox));
        });
    }

    #[gpui::test]
    async fn only_deleting_takes_a_thread_out_of_the_results(cx: &mut TestAppContext) {
        let (store, _provider) = planner(cx).await;
        let receipts = store.read_with(cx, |store, _| {
            let mut labels = store.labels().iter();
            labels.find(|l| l.name == "Receipts").unwrap().id
        });
        // Coming from the label that is taken off.
        store.update(cx, |store, cx| store.select_label(receipts, cx));
        search(cx, &store, "other");
        wait_for_threads(cx, &store, 5).await;
        let ids: Vec<_> = store.read_with(cx, |store, _| match store.threads_state() {
            Loadable::Ready(threads) => threads.iter().map(|t| t.id).collect(),
            _ => vec![],
        });
        store.update(cx, |store, cx| {
            store.label_thread(ids[0], receipts, true, cx);
            store.label_thread(ids[0], receipts, false, cx);
            store.change_thread(ids[1], ThreadAction::Archive, cx);
            assert_eq!(subjects(store).len(), 5);
            store.change_thread(ids[2], ThreadAction::Trash, cx);
            assert_eq!(subjects(store).len(), 4);
        });
        cx.condition(&store, |store, _| !store.is_changing()).await;
        cx.run_until_parked();
        wait_for_threads(cx, &store, 4).await;
    }

    #[gpui::test]
    async fn a_refused_change_comes_back_into_the_results(cx: &mut TestAppContext) {
        let (store, provider) = planner(cx).await;
        search(cx, &store, "other");
        wait_for_threads(cx, &store, 5).await;
        provider.expect_change(Err(CoreError::Network("offline".to_owned())));
        store.update(cx, |store, cx| {
            let Loadable::Ready(threads) = store.threads_state() else {
                unreachable!("the results are loaded");
            };
            let id = threads[0].id;
            store.change_thread(id, ThreadAction::Trash, cx);
            assert_eq!(subjects(store).len(), 4);
        });
        wait_for_threads(cx, &store, 5).await;
        store.read_with(cx, |store, _| {
            assert_eq!(subjects(store), ["other"; 5]);
            assert_eq!(store.search_query(), Some("other"));
        });
    }

    #[gpui::test]
    async fn loaded_results_stay_when_a_space_is_typed_or_mail_changes(cx: &mut TestAppContext) {
        let (store, provider) = planner(cx).await;
        let starts_with = |subject: &'static str| {
            move |store: &mut AppStore, _: &mut Context<AppStore>| {
                subjects(store).first().is_some_and(|s| s == subject)
            }
        };
        search(cx, &store, "plan");
        cx.condition(&store, starts_with("plan 249")).await;
        store.update(cx, |store, cx| store.load_more(cx));
        wait_for_threads(cx, &store, 200).await;

        search(cx, &store, "plan ");
        cx.run_until_parked();
        store.read_with(cx, |store, _| assert_eq!(subjects(store).len(), 200));

        provider.expect_changes(Some(MailChanges {
            deleted: vec!["p249".to_owned()],
            history_id: "101".to_owned(),
            ..MailChanges::default()
        }));
        store.read_with(cx, |store, _| store.refresh());
        cx.condition(&store, starts_with("plan 248")).await;
        store.read_with(cx, |store, _| assert_eq!(subjects(store).len(), 200));
    }

    #[gpui::test]
    async fn a_search_from_an_empty_label_waits_before_it_says_nothing_was_found(
        cx: &mut TestAppContext,
    ) {
        let (store, _provider) = planner(cx).await;
        store.update(cx, |store, cx| {
            store.select_system_label(SystemLabel::Sent, cx);
        });
        wait_for_threads(cx, &store, 0).await;
        search(cx, &store, "other");
        store.read_with(cx, |store, _| {
            assert!(matches!(store.threads_state(), Loadable::Loading));
        });
        wait_for_threads(cx, &store, 5).await;
    }
}
