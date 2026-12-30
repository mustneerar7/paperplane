//! In-memory fakes of the ports, for tests in core and in other crates.
//!
//! Enabled by the `test-support` feature, and always on in core's own tests.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::channel::oneshot;

use crate::error::{CoreError, CoreResult};
use crate::model::{
    Account, AccountId, AccountStatus, Attachment, Contact, ContactUse, Draft, DraftAttachment,
    DraftAttachmentId, DraftId, Label, LabelColor, LabelId, LabelKind, MailChanges, MessageBatch,
    MessageBody, MessageHeader, MessageId, MessageKind, NewAccount, NewLabel, NewMessage,
    ProviderKind, RichDoc, SavedDraft, Secret, SettingKey, Signature, SignatureId, SyncState,
    SystemLabel, Thread, ThreadAction, ThreadCursor, ThreadId, ThreadSummary, Timestamp,
    UpdateInfo, UpdateSupport,
};
use crate::ports::{
    AccountRepository, ComposeRepository, DownloadProgress, MailRepository, SecretStore,
    SettingsRepository, StagedUpdate, SyncStateRepository, Updater,
};
use crate::provider::{
    AccessGrant, AccessTokens, AuthProvider, LoginOutcome, LoginSession, MailProvider,
    MessageFilter, ProviderFuture,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic in another test thread must not cascade, so ignore poisoning.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A [`SettingsRepository`] backed by a `HashMap`.
#[derive(Debug, Default)]
pub struct InMemorySettings {
    values: Mutex<HashMap<SettingKey, String>>,
}

impl InMemorySettings {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn values(&self) -> MutexGuard<'_, HashMap<SettingKey, String>> {
        // A panic in another test thread must not cascade, so ignore poisoning.
        self.values.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SettingsRepository for InMemorySettings {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>> {
        Ok(self.values().get(&key).cloned())
    }

    fn set(&self, key: SettingKey, value: &str) -> CoreResult<()> {
        self.values().insert(key, value.to_owned());
        Ok(())
    }
}

/// A [`SecretStore`] backed by a `HashMap`, so tests never touch the real Keychain.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    secrets: Mutex<HashMap<AccountId, Secret>>,
}

impl InMemorySecretStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn secrets(&self) -> MutexGuard<'_, HashMap<AccountId, Secret>> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for InMemorySecretStore {
    fn put(&self, account: AccountId, secret: &Secret) -> CoreResult<()> {
        self.secrets().insert(account, secret.clone());
        Ok(())
    }

    fn get(&self, account: AccountId) -> CoreResult<Option<Secret>> {
        Ok(self.secrets().get(&account).cloned())
    }

    fn delete(&self, account: AccountId) -> CoreResult<()> {
        self.secrets().remove(&account);
        Ok(())
    }
}

/// An [`AccountRepository`] backed by a `Vec`, with the same upsert rule as the database:
/// signing the same provider and email in again updates that account.
#[derive(Debug, Default)]
pub struct InMemoryAccounts {
    state: Mutex<AccountsState>,
}

#[derive(Debug, Default)]
struct AccountsState {
    last_id: i64,
    accounts: Vec<Account>,
}

impl InMemoryAccounts {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, AccountsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AccountRepository for InMemoryAccounts {
    fn insert(&self, new: &NewAccount) -> CoreResult<Account> {
        let mut state = self.state();
        let existing = state
            .accounts
            .iter_mut()
            .find(|a| a.provider == new.provider && a.email == new.email);
        if let Some(account) = existing {
            account.display_name.clone_from(&new.display_name);
            account.avatar.clone_from(&new.avatar);
            account.scopes.clone_from(&new.scopes);
            account.status = new.status;
            return Ok(account.clone());
        }
        state.last_id += 1;
        let account = Account {
            id: AccountId::new(state.last_id),
            provider: new.provider,
            email: new.email.clone(),
            display_name: new.display_name.clone(),
            avatar: new.avatar.clone(),
            scopes: new.scopes.clone(),
            status: new.status,
            created_at: Timestamp::now(),
        };
        state.accounts.push(account.clone());
        Ok(account)
    }

    fn get(&self, id: AccountId) -> CoreResult<Option<Account>> {
        Ok(self.state().accounts.iter().find(|a| a.id == id).cloned())
    }

    fn list(&self) -> CoreResult<Vec<Account>> {
        Ok(self.state().accounts.clone())
    }

    fn update_status(&self, id: AccountId, status: AccountStatus) -> CoreResult<()> {
        let mut state = self.state();
        let account = state
            .accounts
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or(CoreError::NotFound("account"))?;
        account.status = status;
        Ok(())
    }

    fn delete(&self, id: AccountId) -> CoreResult<()> {
        self.state().accounts.retain(|a| a.id != id);
        Ok(())
    }
}

/// A [`MailRepository`] that keeps labels and messages as they were given, and works threads
/// out from the messages on each read.
#[derive(Debug, Default)]
pub struct InMemoryMail {
    state: Mutex<MailState>,
    sync_state: Arc<InMemorySyncState>,
}

#[derive(Debug, Default)]
struct MailState {
    last_id: i64,
    labels: Vec<(AccountId, Label)>,
    messages: Vec<(AccountId, NewMessage)>,
    /// The remote ids of messages whose reply headers are not known.
    without_reply_headers: HashSet<String>,
    bodies: HashMap<(AccountId, String), MessageBody>,
    /// Every thread ever seen. Its id is its place here, counted from 1.
    threads: Vec<(AccountId, String)>,
}

impl MailState {
    fn header(&self, index: usize) -> MessageHeader {
        let (account, m) = &self.messages[index];
        MessageHeader {
            id: MessageId::new(id_at(index)),
            remote_id: m.remote_id.clone(),
            from_addr: m.from_addr.clone(),
            to_addrs: m.to_addrs.clone(),
            subject: m.subject.clone(),
            date: m.date,
            snippet: m.snippet.clone(),
            size: m.size,
            has_body: self.bodies.contains_key(&(*account, m.remote_id.clone())),
            reply_headers: (!self.without_reply_headers.contains(&m.remote_id))
                .then(|| m.reply_headers.clone()),
        }
    }

    fn thread(&self, index: usize) -> Option<Thread> {
        let (account, remote_id) = self.threads.get(index)?;
        let mut own: Vec<usize> = (0..self.messages.len())
            .filter(|i| {
                let (a, m) = &self.messages[*i];
                a == account && m.thread_remote_id == *remote_id
            })
            .collect();
        own.sort_by_key(|i| self.messages[*i].1.date);
        let (oldest, newest) = (*own.first()?, *own.last()?);
        let any = |label: SystemLabel| {
            let mut messages = own.iter().map(|i| &self.messages[*i].1);
            messages.any(|m| has_label(m, label.remote_id()))
        };
        let mut labels: Vec<LabelId> = self
            .labels
            .iter()
            .filter(|(a, label)| {
                a == account
                    && own
                        .iter()
                        .any(|i| has_label(&self.messages[*i].1, &label.remote_id))
            })
            .map(|(_, label)| label.id)
            .collect();
        labels.sort();
        let own_labels = [SystemLabel::Sent, SystemLabel::Draft].map(SystemLabel::remote_id);
        let received = own.iter().rev().map(|i| &self.messages[*i].1);
        let sender = received
            .filter(|m| !own_labels.iter().any(|label| has_label(m, label)))
            .map(|m| m.from_addr.clone())
            .next();
        Some(Thread {
            account: *account,
            remote_id: remote_id.clone(),
            summary: ThreadSummary {
                id: ThreadId::new(id_at(index)),
                subject: self.messages[oldest].1.subject.clone(),
                snippet: self.messages[newest].1.snippet.clone(),
                last_message_at: self.messages[newest].1.date,
                unread: any(SystemLabel::Unread),
                starred: any(SystemLabel::Starred),
                sender: sender.unwrap_or_default(),
                recipients: self.messages[newest].1.to_addrs.clone(),
                labels,
                has_attachments: own.iter().any(|i| self.messages[*i].1.has_attachments),
            },
            messages: own.into_iter().map(|i| self.header(i)).collect(),
        })
    }
}

fn id_at(index: usize) -> i64 {
    i64::try_from(index).unwrap_or(i64::MAX - 1) + 1
}

fn has_label(message: &NewMessage, remote_id: &str) -> bool {
    message.label_remote_ids.iter().any(|id| id == remote_id)
}

impl InMemoryMail {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores the cursor of each batch in `sync_state`, as the database does.
    pub fn with_sync_state(sync_state: Arc<InMemorySyncState>) -> Self {
        Self {
            sync_state,
            ..Self::default()
        }
    }

    /// Makes every stored message look like one from before reply headers were stored.
    pub fn forget_reply_headers(&self) {
        let mut state = lock(&self.state);
        let ids = state.messages.iter().map(|(_, m)| m.remote_id.clone());
        state.without_reply_headers = ids.collect();
    }

    /// The account's messages, in the order they were first stored.
    pub fn messages(&self, account: AccountId) -> Vec<NewMessage> {
        let state = lock(&self.state);
        let own = state.messages.iter().filter(|(a, _)| *a == account);
        own.map(|(_, message)| message.clone()).collect()
    }
}

impl MailRepository for InMemoryMail {
    fn replace_labels(&self, account: AccountId, labels: &[NewLabel]) -> CoreResult<()> {
        let state = &mut *lock(&self.state);
        let (old, others): (Vec<_>, Vec<_>) =
            state.labels.drain(..).partition(|(a, _)| *a == account);
        state.labels = others;
        for new in labels {
            let known = old.iter().find(|(_, l)| l.remote_id == new.remote_id);
            let id = known.map_or_else(
                || {
                    state.last_id += 1;
                    LabelId::new(state.last_id)
                },
                |(_, l)| l.id,
            );
            let label = Label {
                id,
                remote_id: new.remote_id.clone(),
                name: new.name.clone(),
                kind: new.kind,
                unread_count: new.unread_count,
                color: new.color.clone(),
            };
            state.labels.push((account, label));
        }
        Ok(())
    }

    fn add_label(&self, account: AccountId, label: &NewLabel) -> CoreResult<Label> {
        let mut labels: Vec<NewLabel> = self
            .list_labels(account)?
            .into_iter()
            .filter(|l| l.remote_id != label.remote_id)
            .map(|l| NewLabel {
                remote_id: l.remote_id,
                name: l.name,
                kind: l.kind,
                unread_count: l.unread_count,
                color: l.color,
            })
            .collect();
        labels.push(label.clone());
        self.replace_labels(account, &labels)?;
        let stored = self.list_labels(account)?.into_iter();
        stored
            .into_iter()
            .find(|l| l.remote_id == label.remote_id)
            .ok_or(CoreError::NotFound("label"))
    }

    fn upsert_messages(&self, account: AccountId, batch: &MessageBatch) -> CoreResult<()> {
        let mut state = lock(&self.state);
        for new in &batch.messages {
            state.without_reply_headers.remove(&new.remote_id);
            let thread = (account, new.thread_remote_id.clone());
            if !state.threads.contains(&thread) {
                state.threads.push(thread);
            }
            let stored = state
                .messages
                .iter_mut()
                .find(|(a, m)| *a == account && m.remote_id == new.remote_id);
            match stored {
                Some((_, message)) => message.clone_from(new),
                None => state.messages.push((account, new.clone())),
            }
        }
        match &batch.history_id {
            Some(history_id) => self.sync_state.set_history_id(account, history_id),
            None => Ok(()),
        }
    }

    fn set_message_labels(
        &self,
        account: AccountId,
        message: &str,
        labels: &[String],
    ) -> CoreResult<()> {
        let mut state = lock(&self.state);
        let (_, stored) = state
            .messages
            .iter_mut()
            .find(|(a, m)| *a == account && m.remote_id == message)
            .ok_or(CoreError::NotFound("message"))?;
        stored.label_remote_ids = labels.to_vec();
        Ok(())
    }

    fn change_thread(&self, id: ThreadId, action: ThreadAction) -> CoreResult<()> {
        let thread = self.get_thread(id)?.ok_or(CoreError::NotFound("thread"))?;
        let newest = thread.messages.last().map(|m| m.remote_id.clone());
        let mut state = lock(&self.state);
        for (account, message) in &mut state.messages {
            if *account == thread.account && message.thread_remote_id == thread.remote_id {
                let is_newest = Some(&message.remote_id) == newest.as_ref();
                action.relabel(&mut message.label_remote_ids, is_newest);
            }
        }
        Ok(())
    }

    fn remove_label(&self, account: AccountId, label: LabelId) -> CoreResult<()> {
        let mut state = lock(&self.state);
        let found = state
            .labels
            .iter()
            .position(|(a, l)| *a == account && l.id == label);
        let Some(index) = found else {
            return Ok(());
        };
        let (_, removed) = state.labels.remove(index);
        for (a, message) in &mut state.messages {
            if *a == account {
                message
                    .label_remote_ids
                    .retain(|id| *id != removed.remote_id);
            }
        }
        Ok(())
    }

    fn label_thread(&self, id: ThreadId, label: LabelId, on: bool) -> CoreResult<()> {
        let thread = self.get_thread(id)?.ok_or(CoreError::NotFound("thread"))?;
        let mut state = lock(&self.state);
        let remote_id = state
            .labels
            .iter()
            .find(|(a, l)| *a == thread.account && l.id == label)
            .map(|(_, l)| l.remote_id.clone())
            .ok_or(CoreError::NotFound("label"))?;
        for (account, message) in &mut state.messages {
            if *account == thread.account && message.thread_remote_id == thread.remote_id {
                let ids = &mut message.label_remote_ids;
                ids.retain(|id| *id != remote_id);
                if on {
                    ids.push(remote_id.clone());
                }
            }
        }
        Ok(())
    }

    fn delete_messages(&self, account: AccountId, remote_ids: &[String]) -> CoreResult<()> {
        lock(&self.state)
            .messages
            .retain(|(a, m)| *a != account || !remote_ids.contains(&m.remote_id));
        Ok(())
    }

    fn missing_messages(
        &self,
        account: AccountId,
        remote_ids: &[String],
    ) -> CoreResult<Vec<String>> {
        let stored = self.messages(account);
        let is_missing = |id: &&String| !stored.iter().any(|m| m.remote_id == **id);
        Ok(remote_ids.iter().filter(is_missing).cloned().collect())
    }

    fn message_ids(&self, account: AccountId) -> CoreResult<Vec<String>> {
        let mut messages = self.messages(account);
        messages.sort_by_key(|m| Reverse(m.date));
        Ok(messages.into_iter().map(|m| m.remote_id).collect())
    }

    fn list_labels(&self, account: AccountId) -> CoreResult<Vec<Label>> {
        let state = lock(&self.state);
        let mut labels: Vec<_> = state
            .labels
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, label)| label.clone())
            .collect();
        labels.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        Ok(labels)
    }

    fn list_threads(
        &self,
        account: AccountId,
        label: LabelId,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>> {
        let state = lock(&self.state);
        let Some((_, label)) = state.labels.iter().find(|(_, l)| l.id == label) else {
            return Ok(vec![]);
        };
        let hidden = [SystemLabel::Trash, SystemLabel::Spam].map(SystemLabel::remote_id);
        let shows_hidden = hidden.contains(&label.remote_id.as_str());
        let labelled = |thread: &Thread| {
            state.messages.iter().any(|(a, m)| {
                *a == account
                    && thread.messages.iter().any(|h| h.remote_id == m.remote_id)
                    && has_label(m, &label.remote_id)
                    && (shows_hidden || !hidden.iter().any(|id| has_label(m, id)))
            })
        };
        let order = |c: ThreadCursor| (Reverse(c.last_message_at), c.id);
        let mut threads: Vec<_> = (0..state.threads.len())
            .filter_map(|i| state.thread(i))
            .filter(|t| t.account == account && labelled(t))
            .map(|t| t.summary)
            .filter(|t| before.is_none_or(|b| order(t.cursor()) > order(b)))
            .collect();
        threads.sort_by_key(|t| order(t.cursor()));
        threads.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(threads)
    }

    fn search_threads(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>> {
        let query = query.to_ascii_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        if words.is_empty() {
            return Ok(vec![]);
        }
        let state = lock(&self.state);
        let hidden = [SystemLabel::Trash, SystemLabel::Spam].map(SystemLabel::remote_id);
        let visible = |thread: &Thread| {
            state.messages.iter().any(|(a, m)| {
                *a == account
                    && m.thread_remote_id == thread.remote_id
                    && !hidden.iter().any(|id| has_label(m, id))
            })
        };
        let matches = |thread: &ThreadSummary| {
            let subject = thread.subject.to_ascii_lowercase();
            words.iter().all(|word| subject.contains(word))
        };
        let order = |c: ThreadCursor| (Reverse(c.last_message_at), c.id);
        let mut threads: Vec<_> = (0..state.threads.len())
            .filter_map(|i| state.thread(i))
            .filter(|t| t.account == account && visible(t))
            .map(|t| t.summary)
            .filter(|t| matches(t) && before.is_none_or(|b| order(t.cursor()) > order(b)))
            .collect();
        threads.sort_by_key(|t| order(t.cursor()));
        threads.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(threads)
    }

    fn get_thread(&self, id: ThreadId) -> CoreResult<Option<Thread>> {
        let index = usize::try_from(id.get() - 1).ok();
        Ok(index.and_then(|i| lock(&self.state).thread(i)))
    }

    fn newest_messages(
        &self,
        account: AccountId,
        label: SystemLabel,
        limit: u32,
    ) -> CoreResult<Vec<MessageHeader>> {
        let state = lock(&self.state);
        let mut messages: Vec<_> = (0..state.messages.len())
            .filter(|i| {
                let (a, m) = &state.messages[*i];
                *a == account && has_label(m, label.remote_id())
            })
            .map(|i| state.header(i))
            .collect();
        messages.sort_by_key(|m| Reverse(m.date));
        messages.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(messages)
    }

    fn oldest_message_at(
        &self,
        account: AccountId,
        label: LabelId,
    ) -> CoreResult<Option<Timestamp>> {
        let state = lock(&self.state);
        let Some((_, label)) = state.labels.iter().find(|(_, l)| l.id == label) else {
            return Ok(None);
        };
        let under =
            |(a, m): &&(AccountId, NewMessage)| *a == account && has_label(m, &label.remote_id);
        Ok(state
            .messages
            .iter()
            .filter(under)
            .map(|(_, m)| m.date)
            .min())
    }

    fn get_body(&self, account: AccountId, message: &str) -> CoreResult<Option<MessageBody>> {
        let key = (account, message.to_owned());
        Ok(lock(&self.state).bodies.get(&key).cloned())
    }

    fn set_body(&self, account: AccountId, message: &str, body: &MessageBody) -> CoreResult<()> {
        let mut state = lock(&self.state);
        let is_this = |(a, m): &(AccountId, NewMessage)| *a == account && m.remote_id == message;
        if !state.messages.iter().any(is_this) {
            return Err(CoreError::NotFound("message"));
        }
        let key = (account, message.to_owned());
        let mut body = body.clone();
        if body.attachments.is_none() {
            let before = state.bodies.get(&key);
            body.attachments = before.and_then(|b| b.attachments.clone());
        }
        state.bodies.insert(key, body);
        Ok(())
    }
}

/// A [`ComposeRepository`] that keeps drafts and contacts in lists. Saving stamps drafts with
/// a counter, not the clock, so tests see a stable order.
#[derive(Debug, Default)]
pub struct InMemoryCompose {
    state: Mutex<ComposeState>,
}

#[derive(Debug, Default)]
struct ComposeState {
    last_id: i64,
    drafts: Vec<SavedDraft>,
    /// The content of every file on a draft.
    contents: HashMap<DraftAttachmentId, Vec<u8>>,
    contacts: Vec<(AccountId, Contact)>,
    signatures: Vec<Signature>,
    /// How many more files can be added, or `None` for any number.
    additions_left: Option<usize>,
}

impl InMemoryCompose {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loses the content of a file on a draft, as when its copy was deleted from the disk.
    pub fn lose_attachment(&self, id: DraftAttachmentId) {
        lock(&self.state).contents.remove(&id);
    }

    /// Makes adding a file fail as if the disk was full after the next `count`, or never for
    /// `None`.
    pub fn refuse_attachments_after(&self, count: Option<usize>) {
        lock(&self.state).additions_left = count;
    }

    /// Every contact of the account, in the order first seen.
    pub fn contacts(&self, account: AccountId) -> Vec<Contact> {
        lock(&self.state)
            .contacts
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, c)| c.clone())
            .collect()
    }
}

impl ComposeRepository for InMemoryCompose {
    fn save_draft(&self, id: Option<DraftId>, draft: &Draft) -> CoreResult<DraftId> {
        let mut state = lock(&self.state);
        state.last_id += 1;
        let updated_at = Timestamp::from_millis(state.last_id);
        let id = match id {
            Some(id) => {
                let saved = state
                    .drafts
                    .iter_mut()
                    .find(|d| d.id == id)
                    .ok_or(CoreError::NotFound("draft"))?;
                let attachments = std::mem::take(&mut saved.draft.attachments);
                saved.draft = Draft {
                    attachments,
                    ..draft.clone()
                };
                saved.updated_at = updated_at;
                id
            }
            None => {
                let id = DraftId::new(state.last_id);
                state.drafts.push(SavedDraft {
                    id,
                    draft: Draft {
                        attachments: Vec::new(),
                        ..draft.clone()
                    },
                    updated_at,
                });
                id
            }
        };
        Ok(id)
    }

    fn get_draft(&self, id: DraftId) -> CoreResult<Option<SavedDraft>> {
        Ok(lock(&self.state)
            .drafts
            .iter()
            .find(|d| d.id == id)
            .cloned())
    }

    fn list_drafts(&self, account: AccountId) -> CoreResult<Vec<SavedDraft>> {
        let mut drafts: Vec<_> = lock(&self.state)
            .drafts
            .iter()
            .filter(|d| d.draft.account == account)
            .cloned()
            .collect();
        drafts.sort_by_key(|d| Reverse(d.updated_at));
        Ok(drafts)
    }

    fn delete_draft(&self, id: DraftId) -> CoreResult<()> {
        let mut state = lock(&self.state);
        for draft in state
            .drafts
            .extract_if(.., |d| d.id == id)
            .collect::<Vec<_>>()
        {
            for attachment in draft.draft.attachments {
                state.contents.remove(&attachment.id);
            }
        }
        Ok(())
    }

    fn add_draft_attachment(
        &self,
        draft: DraftId,
        file: &Attachment,
        content: &[u8],
    ) -> CoreResult<DraftAttachment> {
        let mut state = lock(&self.state);
        let state = &mut *state;
        let saved = state
            .drafts
            .iter_mut()
            .find(|d| d.id == draft)
            .ok_or(CoreError::NotFound("draft"))?;
        if let Some(left) = &mut state.additions_left {
            *left = left
                .checked_sub(1)
                .ok_or_else(|| CoreError::Storage("InMemoryCompose: full".to_owned()))?;
        }
        state.last_id += 1;
        let added = DraftAttachment {
            id: DraftAttachmentId::new(state.last_id),
            file: file.clone(),
        };
        saved.draft.attachments.push(added.clone());
        state.contents.insert(added.id, content.to_vec());
        Ok(added)
    }

    fn remove_draft_attachment(&self, id: DraftAttachmentId) -> CoreResult<()> {
        let mut state = lock(&self.state);
        for saved in &mut state.drafts {
            saved.draft.attachments.retain(|a| a.id != id);
        }
        state.contents.remove(&id);
        Ok(())
    }

    fn draft_attachment_contents(
        &self,
        draft: DraftId,
    ) -> CoreResult<Vec<(DraftAttachment, Vec<u8>)>> {
        let state = lock(&self.state);
        let attachments = state.drafts.iter().filter(|d| d.id == draft);
        attachments
            .flat_map(|d| &d.draft.attachments)
            .map(|a| {
                let content = state.contents.get(&a.id).cloned();
                Ok((a.clone(), content.ok_or(CoreError::AttachmentMissing)?))
            })
            .collect()
    }

    fn list_signatures(&self) -> CoreResult<Vec<Signature>> {
        let mut signatures = lock(&self.state).signatures.clone();
        signatures.sort_by_key(|s| (s.account, s.id));
        Ok(signatures)
    }

    fn add_signature(
        &self,
        account: AccountId,
        name: &str,
        body: &RichDoc,
    ) -> CoreResult<SignatureId> {
        let mut state = lock(&self.state);
        state.last_id += 1;
        let id = SignatureId::new(state.last_id);
        let first = state.signatures.iter().all(|s| s.account != account);
        state.signatures.push(Signature {
            id,
            account,
            name: name.to_owned(),
            body: body.clone(),
            default_new: first,
            default_reply: first,
        });
        Ok(id)
    }

    fn update_signature(&self, id: SignatureId, name: &str, body: &RichDoc) -> CoreResult<()> {
        let mut state = lock(&self.state);
        let signature = state
            .signatures
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(CoreError::NotFound("signature"))?;
        name.clone_into(&mut signature.name);
        signature.body = body.clone();
        Ok(())
    }

    fn set_default_signature(
        &self,
        account: AccountId,
        kind: MessageKind,
        signature: Option<SignatureId>,
    ) -> CoreResult<()> {
        let mut state = lock(&self.state);
        for found in state.signatures.iter_mut().filter(|s| s.account == account) {
            let chosen = Some(found.id) == signature;
            match kind {
                MessageKind::New => found.default_new = chosen,
                MessageKind::Reply => found.default_reply = chosen,
            }
        }
        Ok(())
    }

    fn delete_signature(&self, id: SignatureId) -> CoreResult<()> {
        let mut state = lock(&self.state);
        state.signatures.retain(|s| s.id != id);
        for saved in &mut state.drafts {
            saved.draft.signature.take_if(|signature| *signature == id);
        }
        Ok(())
    }

    fn record_contacts(&self, account: AccountId, uses: &[ContactUse]) -> CoreResult<()> {
        let mut state = lock(&self.state);
        for used in uses {
            let key = used.address.key();
            let found = state
                .contacts
                .iter_mut()
                .find(|(a, c)| *a == account && c.address.key() == key);
            let contact = match found {
                Some((_, contact)) => contact,
                None => {
                    state.contacts.push((
                        account,
                        Contact {
                            address: used.address.clone(),
                            use_count: 0,
                            sent_count: 0,
                            last_used_at: used.at,
                        },
                    ));
                    &mut state.contacts.last_mut().expect("just pushed").1
                }
            };
            contact.use_count += 1;
            contact.sent_count += i64::from(used.sent);
            if used.at >= contact.last_used_at {
                contact.last_used_at = used.at;
                if used.address.name.is_some() {
                    contact.address.name.clone_from(&used.address.name);
                }
            }
        }
        Ok(())
    }

    fn search_contacts(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
    ) -> CoreResult<Vec<Contact>> {
        let query = query.to_lowercase();
        let mut found: Vec<_> = self
            .contacts(account)
            .into_iter()
            .filter(|c| {
                let name = c.address.name.as_deref().unwrap_or_default().to_lowercase();
                c.address.key().starts_with(&query)
                    || name.split_whitespace().any(|word| word.starts_with(&query))
                    || name.starts_with(&query)
            })
            .collect();
        found.sort_by_key(|c| {
            (
                Reverse(c.sent_count > 0),
                Reverse(c.use_count),
                Reverse(c.last_used_at),
            )
        });
        found.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(found)
    }
}

/// A [`SyncStateRepository`] backed by a `HashMap`.
#[derive(Debug, Default)]
pub struct InMemorySyncState {
    states: Mutex<HashMap<AccountId, SyncState>>,
}

impl InMemorySyncState {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SyncStateRepository for InMemorySyncState {
    fn get(&self, account: AccountId) -> CoreResult<SyncState> {
        Ok(lock(&self.states)
            .get(&account)
            .cloned()
            .unwrap_or_default())
    }

    fn set_history_id(&self, account: AccountId, history_id: &str) -> CoreResult<()> {
        let mut states = lock(&self.states);
        let state = states.entry(account).or_default();
        state.history_id = Some(history_id.to_owned());
        state.last_error = None;
        Ok(())
    }

    fn record_error(&self, account: AccountId, message: &str) -> CoreResult<()> {
        let mut states = lock(&self.states);
        states.entry(account).or_default().last_error = Some(message.to_owned());
        Ok(())
    }

    fn start_full_sync(&self, account: AccountId, history_id: &str) -> CoreResult<()> {
        let mut states = lock(&self.states);
        states.entry(account).or_default().full_sync_history_id = Some(history_id.to_owned());
        Ok(())
    }

    fn finish_full_sync(&self, account: AccountId) -> CoreResult<()> {
        let mut states = lock(&self.states);
        let state = states.entry(account).or_default();
        state.history_id = state.full_sync_history_id.take();
        state.last_full_sync_at = Some(Timestamp::now());
        state.last_error = None;
        Ok(())
    }
}

/// A Gmail [`MailProvider`] serving a mailbox the test sets up. Like a real one, it gets an
/// access token before each call.
#[derive(Debug, Default)]
pub struct FakeMailProvider {
    state: Arc<Mutex<FakeMailbox>>,
}

#[derive(Debug, Default)]
struct FakeMailbox {
    labels: VecDeque<CoreResult<Vec<NewLabel>>>,
    changes: VecDeque<Option<MailChanges>>,
    history_id: String,
    now: Option<Timestamp>,
    messages: Vec<NewMessage>,
    bodies: HashMap<String, MessageBody>,
    files: HashMap<String, Vec<Vec<u8>>>,
    signature: Option<String>,
    changes_made: VecDeque<CoreResult<()>>,
    sends: VecDeque<CoreResult<()>>,
    fetches_left: Option<usize>,
    tokens_used: Vec<Secret>,
    calls: Vec<MailCall>,
    /// The next download of files waits for this.
    held: Option<oneshot::Receiver<()>>,
}

/// One call a [`FakeMailProvider`] answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailCall {
    Labels,
    HistoryId,
    ChangesSince(String),
    List(MessageFilter),
    /// The label's remote id, and the time the messages are from before.
    ListOlder(String, Option<Timestamp>),
    Fetch(Vec<String>),
    Body(String),
    /// The message, and the positions of its files.
    Attachments(String, Vec<u32>),
    Signature,
    /// The whole message, and the thread it goes into.
    Send(Vec<u8>, Option<String>),
    /// The thread, its newest message, and what to do.
    Change(String, String, ThreadAction),
    /// The thread, the label, and whether it goes on or comes off.
    Label(String, String, bool),
    /// The name and color of a label made.
    CreateLabel(String, Option<LabelColor>),
    /// The label's remote id, and its new name and color.
    UpdateLabel(String, String, Option<LabelColor>),
    /// The label's remote id.
    DeleteLabel(String),
}

impl FakeMailbox {
    fn count_fetch(&mut self) -> CoreResult<()> {
        if let Some(left) = &mut self.fetches_left {
            *left = left
                .checked_sub(1)
                .ok_or_else(|| CoreError::Network("FakeMailProvider: offline".to_owned()))?;
        }
        Ok(())
    }
}

impl FakeMailProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues the answer to the next label list; with nothing queued, there are no labels.
    pub fn expect_labels(&self, result: CoreResult<Vec<NewLabel>>) {
        lock(&self.state).labels.push_back(result);
    }

    /// Queues the answer to the next question about changes, where `None` is an expired
    /// cursor; with nothing queued, nothing changed.
    pub fn expect_changes(&self, changes: Option<MailChanges>) {
        lock(&self.state).changes.push_back(changes);
    }

    pub fn set_history_id(&self, history_id: &str) {
        history_id.clone_into(&mut lock(&self.state).history_id);
    }

    /// Sets the time that a listing of recent mail counts back from.
    pub fn set_now(&self, now: Timestamp) {
        lock(&self.state).now = Some(now);
    }

    /// Sets what is in the mailbox, newest first.
    pub fn set_messages(&self, messages: Vec<NewMessage>) {
        lock(&self.state).messages = messages;
    }

    /// Sets the body of a message; one without a body answers as if it was deleted.
    pub fn set_body(&self, remote_id: &str, body: MessageBody) {
        lock(&self.state).bodies.insert(remote_id.to_owned(), body);
    }

    /// Sets the content of a message's files, by position. The list of them is in its body.
    pub fn set_files(&self, remote_id: &str, contents: Vec<Vec<u8>>) {
        lock(&self.state)
            .files
            .insert(remote_id.to_owned(), contents);
    }

    /// Makes the next download of files take until the returned sender is used or dropped.
    pub fn hold_files(&self) -> oneshot::Sender<()> {
        let (release, held) = oneshot::channel();
        lock(&self.state).held = Some(held);
        release
    }

    /// Whether a download has started to wait since `hold_files`.
    pub fn is_holding_files(&self) -> bool {
        lock(&self.state).held.is_none()
    }

    pub fn set_signature(&self, html: &str) {
        lock(&self.state).signature = Some(html.to_owned());
    }

    /// Queues the answer to the next action on a thread; with nothing queued, it works.
    pub fn expect_change(&self, result: CoreResult<()>) {
        lock(&self.state).changes_made.push_back(result);
    }

    /// Queues the answer to the next message sent; with nothing queued, it goes out.
    pub fn expect_send(&self, result: CoreResult<()>) {
        lock(&self.state).sends.push_back(result);
    }

    /// Makes fetching messages or their files fail as offline after the next `count` times, or
    /// never for `None`.
    pub fn go_offline_after(&self, count: Option<usize>) {
        lock(&self.state).fetches_left = count;
    }

    pub fn tokens_used(&self) -> Vec<Secret> {
        lock(&self.state).tokens_used.clone()
    }

    /// Every call since the last time this was asked.
    pub fn take_calls(&self) -> Vec<MailCall> {
        std::mem::take(&mut lock(&self.state).calls)
    }

    fn answer<T: Send + 'static>(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        call: MailCall,
        answer: impl FnOnce(&mut FakeMailbox) -> CoreResult<T> + Send + 'static,
    ) -> ProviderFuture<T> {
        let state = self.state.clone();
        Box::pin(async move {
            let token = tokens.get(account).await?;
            let mut state = lock(&state);
            state.tokens_used.push(token);
            state.calls.push(call);
            answer(&mut state)
        })
    }
}

impl MailProvider for FakeMailProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gmail
    }

    fn list_labels(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Vec<NewLabel>> {
        self.answer(account, tokens, MailCall::Labels, |mailbox| {
            mailbox.labels.pop_front().unwrap_or(Ok(vec![]))
        })
    }

    fn current_history_id(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<String> {
        self.answer(account, tokens, MailCall::HistoryId, |mailbox| {
            Ok(mailbox.history_id.clone())
        })
    }

    fn changes_since(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        history_id: String,
    ) -> ProviderFuture<Option<MailChanges>> {
        let call = MailCall::ChangesSince(history_id);
        self.answer(account, tokens, call, |mailbox| {
            let unchanged = MailChanges {
                history_id: mailbox.history_id.clone(),
                ..MailChanges::default()
            };
            Ok(mailbox.changes.pop_front().unwrap_or(Some(unchanged)))
        })
    }

    /// Counts the filter's age back from the time `set_now` gave, and ignores it before that.
    /// Leaves out trash, as Gmail does.
    fn list_messages(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        filter: MessageFilter,
    ) -> ProviderFuture<Vec<String>> {
        self.answer(account, tokens, MailCall::List(filter), move |mailbox| {
            let matches = |m: &&NewMessage| {
                let has = |l: SystemLabel| has_label(m, l.remote_id());
                let day = 24 * 60 * 60 * 1000;
                let recent = |days: u32| {
                    mailbox.now.is_none_or(|now| {
                        m.date.as_millis() > now.as_millis() - i64::from(days) * day
                    })
                };
                filter.label.is_none_or(has)
                    && !has(SystemLabel::Trash)
                    && filter.max_age_days.is_none_or(recent)
            };
            let found = mailbox.messages.iter().filter(matches).take(filter.limit);
            Ok(found.map(|m| m.remote_id.clone()).collect())
        })
    }

    /// Rounds `before` to the second, as Gmail does.
    fn list_older(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
        before: Option<Timestamp>,
        limit: usize,
    ) -> ProviderFuture<Vec<String>> {
        let call = MailCall::ListOlder(label.clone(), before);
        self.answer(account, tokens, call, move |mailbox| {
            let second = |t: Timestamp| t.as_millis().div_euclid(1000);
            let matches = |m: &&NewMessage| {
                has_label(m, &label) && before.is_none_or(|b| second(m.date) <= second(b))
            };
            let mut found: Vec<_> = mailbox.messages.iter().filter(matches).collect();
            found.sort_by_key(|m| Reverse(m.date));
            Ok(found
                .into_iter()
                .take(limit)
                .map(|m| m.remote_id.clone())
                .collect())
        })
    }

    fn fetch_messages(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_ids: Vec<String>,
    ) -> ProviderFuture<Vec<NewMessage>> {
        let call = MailCall::Fetch(remote_ids.clone());
        self.answer(account, tokens, call, move |mailbox| {
            mailbox.count_fetch()?;
            let find = |id: &String| mailbox.messages.iter().find(|m| m.remote_id == *id);
            Ok(remote_ids.iter().filter_map(find).cloned().collect())
        })
    }

    fn fetch_body(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_id: String,
    ) -> ProviderFuture<Option<MessageBody>> {
        let call = MailCall::Body(remote_id.clone());
        self.answer(account, tokens, call, move |mailbox| {
            Ok(mailbox.bodies.get(&remote_id).cloned())
        })
    }

    fn fetch_attachments(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        remote_id: String,
        positions: Vec<u32>,
    ) -> ProviderFuture<Option<Vec<Vec<u8>>>> {
        let call = MailCall::Attachments(remote_id.clone(), positions.clone());
        let held = lock(&self.state).held.take();
        let answer = self.answer(account, tokens, call, move |mailbox| {
            mailbox.count_fetch()?;
            let Some(files) = mailbox.files.get(&remote_id) else {
                return Ok(None);
            };
            let content = |position: &u32| {
                let index = usize::try_from(*position).ok()?;
                files.get(index).cloned()
            };
            let contents: Option<_> = positions.iter().map(content).collect();
            contents.ok_or(CoreError::NotFound("attachment")).map(Some)
        });
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.await;
            }
            answer.await
        })
    }

    fn signature(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Option<String>> {
        self.answer(account, tokens, MailCall::Signature, |mailbox| {
            Ok(mailbox.signature.clone())
        })
    }

    /// Records the message, but puts nothing in the mailbox.
    fn send_message(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        raw: Vec<u8>,
        thread_remote_id: Option<String>,
    ) -> ProviderFuture<()> {
        let call = MailCall::Send(raw, thread_remote_id);
        self.answer(account, tokens, call, |mailbox| {
            mailbox.sends.pop_front().unwrap_or(Ok(()))
        })
    }

    /// Records the action, but leaves the mailbox as the test set it.
    fn change_thread(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        thread: String,
        newest_message: String,
        action: ThreadAction,
    ) -> ProviderFuture<()> {
        let call = MailCall::Change(thread, newest_message, action);
        self.answer(account, tokens, call, |mailbox| {
            mailbox.changes_made.pop_front().unwrap_or(Ok(()))
        })
    }

    /// Records it, answered from the same queue as [`Self::expect_change`]. The label made
    /// has the remote id `Label_` and its name.
    fn create_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        name: String,
        color: Option<LabelColor>,
    ) -> ProviderFuture<NewLabel> {
        let call = MailCall::CreateLabel(name.clone(), color);
        self.answer(account, tokens, call, move |mailbox| {
            mailbox.changes_made.pop_front().unwrap_or(Ok(()))?;
            Ok(NewLabel {
                remote_id: format!("Label_{name}"),
                name,
                kind: LabelKind::User,
                unread_count: 0,
                color: color.map(|c| c.background.to_owned()),
            })
        })
    }

    /// Records it, answered from the same queue as [`Self::expect_change`]. The label keeps
    /// its remote id.
    fn update_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
        name: String,
        color: Option<LabelColor>,
    ) -> ProviderFuture<NewLabel> {
        let call = MailCall::UpdateLabel(label.clone(), name.clone(), color);
        self.answer(account, tokens, call, move |mailbox| {
            mailbox.changes_made.pop_front().unwrap_or(Ok(()))?;
            Ok(NewLabel {
                remote_id: label,
                name,
                kind: LabelKind::User,
                unread_count: 0,
                color: color.map(|c| c.background.to_owned()),
            })
        })
    }

    /// Records it, answered from the same queue as [`Self::expect_change`].
    fn delete_label(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        label: String,
    ) -> ProviderFuture<()> {
        self.answer(account, tokens, MailCall::DeleteLabel(label), |mailbox| {
            mailbox.changes_made.pop_front().unwrap_or(Ok(()))
        })
    }

    /// Records the change, answered from the same queue as [`Self::expect_change`].
    fn label_thread(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
        thread: String,
        label: String,
        on: bool,
    ) -> ProviderFuture<()> {
        let call = MailCall::Label(thread, label, on);
        self.answer(account, tokens, call, |mailbox| {
            mailbox.changes_made.pop_front().unwrap_or(Ok(()))
        })
    }
}

/// A Gmail [`AuthProvider`] that the test scripts: each login, refresh and revoke answers
/// with what the test queued, and everything it was sent is recorded.
#[derive(Debug, Default)]
pub struct FakeAuthProvider {
    logins: Mutex<VecDeque<oneshot::Receiver<CoreResult<LoginOutcome>>>>,
    login_hints: Mutex<Vec<Option<String>>>,
    refreshes: Mutex<VecDeque<CoreResult<AccessGrant>>>,
    refreshed_with: Mutex<Vec<Secret>>,
    revokes: Mutex<VecDeque<CoreResult<()>>>,
    revoked: Mutex<Vec<Secret>>,
}

impl FakeAuthProvider {
    /// The URL every fake login hands out.
    pub const LOGIN_URL: &'static str = "https://login.example/consent";

    pub fn new() -> Self {
        Self::default()
    }

    /// Queues one login and returns the sender that finishes it. Dropping the sender fails
    /// the login as cancelled; `is_canceled` on it tells whether core gave up on the login.
    pub fn expect_login(&self) -> oneshot::Sender<CoreResult<LoginOutcome>> {
        let (tx, rx) = oneshot::channel();
        lock(&self.logins).push_back(rx);
        tx
    }

    /// The login hint of every login so far.
    pub fn login_hints(&self) -> Vec<Option<String>> {
        lock(&self.login_hints).clone()
    }

    /// Queues the answer to the next refresh.
    pub fn expect_refresh(&self, result: CoreResult<AccessGrant>) {
        lock(&self.refreshes).push_back(result);
    }

    /// The refresh token of every refresh so far.
    pub fn refreshed_with(&self) -> Vec<Secret> {
        lock(&self.refreshed_with).clone()
    }

    /// Queues the answer to the next revoke; revokes succeed when nothing is queued.
    pub fn expect_revoke(&self, result: CoreResult<()>) {
        lock(&self.revokes).push_back(result);
    }

    /// The refresh token of every revoke so far.
    pub fn revoked(&self) -> Vec<Secret> {
        lock(&self.revoked).clone()
    }
}

impl AuthProvider for FakeAuthProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gmail
    }

    fn begin_login(&self, login_hint: Option<String>) -> ProviderFuture<LoginSession> {
        lock(&self.login_hints).push(login_hint);
        let login = lock(&self.logins).pop_front();
        Box::pin(async move {
            let rx = login.ok_or_else(|| {
                CoreError::Network("FakeAuthProvider: no login was expected".to_owned())
            })?;
            Ok(LoginSession::new(Self::LOGIN_URL, async move {
                rx.await.unwrap_or(Err(CoreError::Cancelled))
            }))
        })
    }

    fn refresh_access_token(&self, refresh_token: Secret) -> ProviderFuture<AccessGrant> {
        lock(&self.refreshed_with).push(refresh_token);
        let result = lock(&self.refreshes).pop_front().unwrap_or_else(|| {
            Err(CoreError::Network(
                "FakeAuthProvider: no refresh was expected".to_owned(),
            ))
        });
        Box::pin(async move { result })
    }

    fn revoke(&self, refresh_token: Secret) -> ProviderFuture<()> {
        lock(&self.revoked).push(refresh_token);
        let result = lock(&self.revokes).pop_front().unwrap_or(Ok(()));
        Box::pin(async move { result })
    }
}

/// An [`Updater`] whose checks and downloads answer with what the test queued. With nothing
/// queued, there is no update and every download works.
#[derive(Debug)]
pub struct FakeUpdater {
    support: UpdateSupport,
    checks: Mutex<VecDeque<oneshot::Receiver<CoreResult<Option<UpdateInfo>>>>>,
    checked: Mutex<usize>,
    downloads: Mutex<VecDeque<oneshot::Receiver<CoreResult<()>>>>,
    downloaded: Mutex<Vec<String>>,
    installed: Arc<Mutex<Vec<(String, bool)>>>,
}

impl FakeUpdater {
    pub fn new(support: UpdateSupport) -> Self {
        Self {
            support,
            checks: Mutex::default(),
            checked: Mutex::default(),
            downloads: Mutex::default(),
            downloaded: Mutex::default(),
            installed: Arc::default(),
        }
    }

    pub fn release(version: &str) -> UpdateInfo {
        UpdateInfo {
            version: version.to_owned(),
            notes_url: format!("https://releases.example/{version}"),
            notes: None,
            size: 1000,
        }
    }

    /// Queues one check and returns the sender that finishes it.
    pub fn hold_check(&self) -> oneshot::Sender<CoreResult<Option<UpdateInfo>>> {
        let (tx, rx) = oneshot::channel();
        lock(&self.checks).push_back(rx);
        tx
    }

    pub fn expect_check(&self, result: CoreResult<Option<UpdateInfo>>) {
        let _ = self.hold_check().send(result);
    }

    /// Queues one download, which stops half way until the returned sender finishes it.
    pub fn hold_download(&self) -> oneshot::Sender<CoreResult<()>> {
        let (tx, rx) = oneshot::channel();
        lock(&self.downloads).push_back(rx);
        tx
    }

    pub fn expect_download(&self, result: CoreResult<()>) {
        let _ = self.hold_download().send(result);
    }

    /// How many checks there were so far.
    pub fn checked(&self) -> usize {
        *lock(&self.checked)
    }

    /// The version of every download so far.
    pub fn downloaded(&self) -> Vec<String> {
        lock(&self.downloaded).clone()
    }

    /// The version of every install so far, and whether it was to restart the app.
    pub fn installed(&self) -> Vec<(String, bool)> {
        lock(&self.installed).clone()
    }
}

impl Updater for FakeUpdater {
    fn support(&self) -> UpdateSupport {
        self.support
    }

    fn check(&self) -> ProviderFuture<Option<UpdateInfo>> {
        *lock(&self.checked) += 1;
        let check = lock(&self.checks).pop_front();
        Box::pin(async move {
            match check {
                Some(rx) => rx.await.unwrap_or(Err(CoreError::Cancelled)),
                None => Ok(None),
            }
        })
    }

    fn stage(
        &self,
        update: &UpdateInfo,
        progress: DownloadProgress,
    ) -> ProviderFuture<Arc<dyn StagedUpdate>> {
        lock(&self.downloaded).push(update.version.clone());
        let download = lock(&self.downloads).pop_front();
        let half = update.size / 2;
        let staged = FakeStagedUpdate {
            version: update.version.clone(),
            installed: self.installed.clone(),
        };
        Box::pin(async move {
            progress(half);
            if let Some(rx) = download {
                rx.await.unwrap_or(Err(CoreError::Cancelled))?;
            }
            Ok(Arc::new(staged) as Arc<dyn StagedUpdate>)
        })
    }
}

#[derive(Debug)]
struct FakeStagedUpdate {
    version: String,
    installed: Arc<Mutex<Vec<(String, bool)>>>,
}

impl StagedUpdate for FakeStagedUpdate {
    fn restart_path(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/Applications/Paperplane.app"))
    }

    fn install(&self, restart: bool) -> CoreResult<()> {
        lock(&self.installed).push((self.version.clone(), restart));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_account(email: &str) -> NewAccount {
        NewAccount {
            provider: ProviderKind::Gmail,
            email: email.to_owned(),
            display_name: None,
            avatar: None,
            scopes: vec![],
            status: AccountStatus::Active,
        }
    }

    #[test]
    fn signing_the_same_account_in_again_updates_it() {
        let accounts = InMemoryAccounts::new();
        let first = accounts.insert(&new_account("ada@example.com")).unwrap();
        let other = accounts.insert(&new_account("bob@example.com")).unwrap();
        let mut again = new_account("ada@example.com");
        again.display_name = Some("Ada".to_owned());
        let updated = accounts.insert(&again).unwrap();

        assert_eq!(updated.id, first.id);
        assert_ne!(other.id, first.id);
        assert_eq!(updated.display_name.as_deref(), Some("Ada"));
        assert_eq!(accounts.list().unwrap().len(), 2);
    }

    #[test]
    fn status_changes_and_deletes() {
        let accounts = InMemoryAccounts::new();
        let id = accounts.insert(&new_account("ada@example.com")).unwrap().id;
        accounts
            .update_status(id, AccountStatus::NeedsReauth)
            .unwrap();
        assert_eq!(
            accounts.get(id).unwrap().unwrap().status,
            AccountStatus::NeedsReauth
        );
        accounts.delete(id).unwrap();
        assert_eq!(accounts.get(id).unwrap(), None);
        assert_eq!(
            accounts.update_status(id, AccountStatus::Active),
            Err(CoreError::NotFound("account"))
        );
    }

    #[test]
    fn secrets_round_trip_per_account() {
        let store = InMemorySecretStore::new();
        let (a, b) = (AccountId::new(1), AccountId::new(2));
        store.put(a, &Secret::new("first")).unwrap();
        store.put(b, &Secret::new("other")).unwrap();
        store.put(a, &Secret::new("replaced")).unwrap();

        assert_eq!(store.get(a).unwrap(), Some(Secret::new("replaced")));
        assert_eq!(store.get(b).unwrap(), Some(Secret::new("other")));
        assert_eq!(store.get(AccountId::new(3)).unwrap(), None);
    }

    #[test]
    fn delete_removes_and_tolerates_a_missing_secret() {
        let store = InMemorySecretStore::new();
        let a = AccountId::new(1);
        store.put(a, &Secret::new("token")).unwrap();
        store.delete(a).unwrap();
        store.delete(a).unwrap();
        assert_eq!(store.get(a).unwrap(), None);
    }
}
