//! Keeps stored mail in step with the provider.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use futures::future::join_all;

use crate::Inner;
use crate::error::{CoreError, CoreResult};
use crate::events::{CoreEvent, EventBus};
use crate::model::{
    AccountId, Label, LabelColor, MailChanges, MessageAttachment, MessageBatch, MessageBody,
    ProviderKind, SyncState, SystemLabel, Thread, ThreadAction,
};
use crate::ports::{AccountRepository, ComposeRepository, MailRepository, SyncStateRepository};
use crate::provider::{AccessTokens, MailProvider, MessageFilter};
use crate::runtime::{CoreTask, blocking};
use crate::services::{AccountService, contact_uses};

const INBOX_FIRST: MessageFilter = MessageFilter {
    label: Some(SystemLabel::Inbox),
    max_age_days: None,
    limit: 100,
};

const RECENT: MessageFilter = MessageFilter {
    label: None,
    max_age_days: Some(90),
    limit: 2000,
};

const BATCH_SIZE: usize = 100;

/// How many older messages one step down a list asks for.
const OLDER_PAGE: usize = 100;

const PREFETCH_COUNT: u32 = 50;

/// Bigger messages are nearly all attachment, which is too much to download unasked.
const PREFETCH_MAX_SIZE: i64 = 1024 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct SyncService<'a> {
    inner: &'a Inner,
}

impl<'a> SyncService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// Keeps every active account up to date from now on. Calling it again does nothing.
    pub fn start(&self) {
        self.inner.scheduler.start(self.inner);
    }

    /// Syncs every active account now instead of when its turn comes.
    pub fn refresh(&self) {
        self.inner.scheduler.refresh();
    }

    /// Accounts sync more often while the user is looking at the app.
    pub fn set_foreground(&self, foreground: bool) {
        self.inner.scheduler.set_foreground(foreground);
    }

    /// Downloads the account's labels and replaces the stored ones.
    pub fn sync_labels(&self, account: AccountId) -> CoreTask<()> {
        let sync = self.prepare(account);
        self.inner
            .runtime
            .spawn(async move { sync.await?.labels().await })
    }

    /// Brings the account up to date: a full sync the first time or when the stored cursor
    /// has expired, and otherwise only what changed. Run only one sync per account at a time;
    /// after [`Self::start`], use [`Self::refresh`] instead.
    pub fn sync(&self, account: AccountId) -> CoreTask<()> {
        let sync = self.prepare(account);
        self.inner
            .runtime
            .spawn(async move { sync.await?.sync().await })
    }

    /// Downloads the account's labels and recent mail, the newest inbox messages first, and
    /// fetches mail stored by an earlier full sync again. An interrupted first sync carries
    /// on where it stopped.
    pub fn full_sync(&self, account: AccountId) -> CoreTask<()> {
        let sync = self.prepare(account);
        self.inner
            .runtime
            .spawn(async move { sync.await?.full_sync().await })
    }

    pub(crate) fn prepare(
        &self,
        account: AccountId,
    ) -> impl Future<Output = CoreResult<AccountSync>> + Send + use<> {
        SyncPorts::new(self.inner).prepare(account)
    }
}

/// What syncing needs from [`Inner`], for tasks that must not hold on to it.
#[derive(Clone)]
pub(crate) struct SyncPorts {
    pub(crate) accounts: Arc<dyn AccountRepository>,
    providers: HashMap<ProviderKind, Arc<dyn MailProvider>>,
    tokens: Arc<dyn AccessTokens>,
    pub(crate) mail: Arc<dyn MailRepository>,
    compose: Arc<dyn ComposeRepository>,
    state: Arc<dyn SyncStateRepository>,
    bus: EventBus,
}

impl SyncPorts {
    pub(crate) fn new(inner: &Inner) -> Self {
        Self {
            accounts: inner.accounts.clone(),
            providers: inner.mail_providers.clone(),
            tokens: AccountService::new(inner).access_tokens(),
            mail: inner.mail.clone(),
            compose: inner.compose.clone(),
            state: inner.sync_state.clone(),
            bus: inner.bus.clone(),
        }
    }

    /// The stored body of a message, or else the downloaded one, which is then stored.
    pub(crate) async fn body(
        self,
        account: AccountId,
        remote_id: String,
    ) -> CoreResult<MessageBody> {
        let (mail, id) = (self.mail.clone(), remote_id.clone());
        if let Some(body) = blocking(move || mail.get_body(account, &id)).await? {
            return Ok(body);
        }
        self.prepare(account).await?.fetch_body(remote_id).await
    }

    /// The stored list of a message's files, or else the one in the downloaded message, which is
    /// then stored.
    pub(crate) async fn attachments(
        self,
        account: AccountId,
        remote_id: String,
    ) -> CoreResult<Vec<MessageAttachment>> {
        let (mail, id) = (self.mail.clone(), remote_id.clone());
        let stored = blocking(move || mail.get_body(account, &id)).await?;
        if let Some(files) = stored.and_then(|body| body.attachments) {
            return Ok(files);
        }
        let body = self.prepare(account).await?.fetch_body(remote_id).await?;
        Ok(body.attachments.unwrap_or_default())
    }

    pub(crate) async fn prepare(self, account: AccountId) -> CoreResult<AccountSync> {
        let accounts = self.accounts;
        let kind = blocking(move || accounts.get(account))
            .await?
            .ok_or(CoreError::NotFound("account"))?
            .provider;
        let provider = self
            .providers
            .get(&kind)
            .cloned()
            .ok_or(CoreError::ProviderNotConfigured(kind))?;
        Ok(AccountSync {
            account,
            provider,
            tokens: self.tokens,
            mail: self.mail,
            compose: self.compose,
            state: self.state,
            bus: self.bus,
        })
    }
}

/// Everything syncing one account needs.
pub(crate) struct AccountSync {
    account: AccountId,
    provider: Arc<dyn MailProvider>,
    tokens: Arc<dyn AccessTokens>,
    mail: Arc<dyn MailRepository>,
    compose: Arc<dyn ComposeRepository>,
    state: Arc<dyn SyncStateRepository>,
    bus: EventBus,
}

// `MailChanged` is emitted on the blocking pool, right after the write it announces, so a
// dropped task cannot store something and then never say so.
impl AccountSync {
    pub(crate) async fn sync(&self) -> CoreResult<()> {
        self.run(self.update()).await
    }

    async fn full_sync(&self) -> CoreResult<()> {
        self.run(async { self.full().await.map(|()| true) }).await
    }

    // `sync` says whether it was a full one.
    async fn run(&self, sync: impl Future<Output = CoreResult<bool>>) -> CoreResult<()> {
        let account = self.account;
        self.bus.emit(CoreEvent::SyncStarted(account));
        let was_full = match sync.await {
            Ok(was_full) => was_full,
            Err(error) => {
                let (state, message) = (self.state.clone(), error.user_message());
                if let Err(error) = blocking(move || state.record_error(account, message)).await {
                    tracing::warn!(account = account.get(), %error, "could not record a sync error");
                }
                self.bus.emit(CoreEvent::SyncFailed(account, error.clone()));
                return Err(error);
            }
        };
        self.bus.emit(CoreEvent::SyncFinished(account));

        // The sync itself is done, so a failure here is not the sync's.
        if was_full && let Err(error) = self.prefetch_bodies().await {
            tracing::warn!(account = account.get(), %error, "could not prefetch message bodies");
        }
        Ok(())
    }

    async fn labels(&self) -> CoreResult<()> {
        let account = self.account;
        let labels = self
            .provider
            .list_labels(account, self.tokens.clone())
            .await?;
        let (mail, bus) = (self.mail.clone(), self.bus.clone());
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

    // Returns whether it took a full sync.
    async fn update(&self) -> CoreResult<bool> {
        let state = self.stored_state().await?;
        let Some(history_id) = &state.history_id else {
            self.full().await?;
            return Ok(true);
        };
        let (provider, tokens) = (&self.provider, self.tokens.clone());
        let changes = provider
            .changes_since(self.account, tokens, history_id.clone())
            .await?;
        match changes {
            None => {
                tracing::info!(
                    account = self.account.get(),
                    "the sync cursor expired, so syncing everything again"
                );
                self.full().await?;
                return Ok(true);
            }
            // Most passes end here, so they write nothing unless there is news.
            Some(changes)
                if changes.is_empty()
                    && changes.history_id == *history_id
                    && state.last_error.is_none() => {}
            Some(changes) => self.apply(changes).await?,
        }
        Ok(false)
    }

    // Safe to repeat: until the last write stores the new cursor, the next pass sees the same
    // changes again.
    async fn apply(&self, changes: MailChanges) -> CoreResult<()> {
        let account = self.account;
        if !changes.is_empty() {
            tracing::debug!(
                account = account.get(),
                added = changes.added.len(),
                relabelled = changes.relabelled.len(),
                deleted = changes.deleted.len(),
                "applying changes"
            );
            // Unread counts come with the labels, and so do labels made since the last pass.
            self.labels().await?;
        }
        if !changes.deleted.is_empty() {
            let (mail, bus) = (self.mail.clone(), self.bus.clone());
            blocking(move || {
                mail.delete_messages(account, &changes.deleted)?;
                bus.emit(CoreEvent::MailChanged(account));
                Ok(())
            })
            .await?;
        }

        // A label change on mail from before the sync window must not pull that mail in.
        let unknown = self.missing(changes.relabelled.clone()).await?;
        let unknown: HashSet<_> = unknown.into_iter().collect();
        let mut remote_ids = changes.added;
        remote_ids.extend(
            changes
                .relabelled
                .into_iter()
                .filter(|id| !unknown.contains(id)),
        );

        let mut batches = remote_ids.chunks(BATCH_SIZE).peekable();
        if batches.peek().is_none() {
            let state = self.state.clone();
            return blocking(move || state.set_history_id(account, &changes.history_id)).await;
        }
        while let Some(batch) = batches.next() {
            let is_last = batches.peek().is_none();
            let history_id = is_last.then(|| changes.history_id.clone());
            self.fetch(batch, history_id, None).await?;
        }
        Ok(())
    }

    async fn full(&self) -> CoreResult<()> {
        let account = self.account;
        let first = self.begin_full().await?;
        self.labels().await?;

        let inbox = self.list(INBOX_FIRST).await?;
        let wanted = if first {
            self.missing(inbox.clone()).await?
        } else {
            inbox.clone()
        };
        for batch in wanted.chunks(BATCH_SIZE) {
            self.fetch(batch, None, None).await?;
        }

        let mut seen: HashSet<String> = inbox.iter().cloned().collect();
        let mut rest = self.list(RECENT).await?;
        if !first {
            // Stored mail the listings leave out is old, in Spam or Trash, or deleted. Only
            // fetching it tells which, and brings its labels up to date.
            let mail = self.mail.clone();
            rest.extend(blocking(move || mail.message_ids(account)).await?);
        }
        rest.retain(|id| seen.insert(id.clone()));
        let total = seen.len();
        if first {
            rest = self.missing(rest).await?;
        }
        let mut done = total - rest.len();
        for batch in rest.chunks(BATCH_SIZE) {
            done += batch.len();
            self.fetch(batch, None, Some((done, total))).await?;
        }

        let state = self.state.clone();
        blocking(move || state.finish_full_sync(account)).await?;
        tracing::info!(
            account = account.get(),
            messages = total,
            "full sync finished"
        );
        Ok(())
    }

    async fn prefetch_bodies(&self) -> CoreResult<()> {
        let (account, mail) = (self.account, self.mail.clone());
        let newest =
            blocking(move || mail.newest_messages(account, SystemLabel::Inbox, PREFETCH_COUNT))
                .await?;
        let fetches = newest
            .into_iter()
            .filter(|m| !m.has_body && m.size <= PREFETCH_MAX_SIZE)
            .map(|m| self.fetch_body(m.remote_id));
        // One message that cannot be read must not stop the others.
        let failed = join_all(fetches).await.into_iter().filter(Result::is_err);
        tracing::debug!(
            account = account.get(),
            failed = failed.count(),
            "prefetched message bodies"
        );
        Ok(())
    }

    pub(crate) async fn fetch_body(&self, remote_id: String) -> CoreResult<MessageBody> {
        let account = self.account;
        let body = self
            .provider
            .fetch_body(account, self.tokens.clone(), remote_id.clone())
            .await?
            .ok_or(CoreError::NotFound("message"))?;
        let mail = self.mail.clone();
        blocking(move || {
            mail.set_body(account, &remote_id, &body)?;
            Ok(body)
        })
        .await
    }

    pub(crate) async fn fetch_attachments(
        &self,
        remote_id: String,
        positions: Vec<u32>,
    ) -> CoreResult<Vec<Vec<u8>>> {
        self.provider
            .fetch_attachments(self.account, self.tokens.clone(), remote_id, positions)
            .await?
            .ok_or(CoreError::NotFound("message"))
    }

    /// Stores up to a page of the label's messages from before the oldest one stored, for a
    /// list that reached the end of the stored mail. Returns whether the provider may have more.
    pub(crate) async fn fetch_older(&self, label: Label) -> CoreResult<bool> {
        let (account, mail) = (self.account, self.mail.clone());
        let oldest = blocking(move || mail.oldest_message_at(account, label.id)).await?;
        let listed = self
            .provider
            .list_older(
                account,
                self.tokens.clone(),
                label.remote_id,
                oldest,
                OLDER_PAGE,
            )
            .await?;
        let full = listed.len() >= OLDER_PAGE;
        // Only the ones from the oldest one's second can be stored already. When nothing is
        // new, asking again would bring the same.
        let wanted = self.missing(listed).await?;
        for batch in wanted.chunks(BATCH_SIZE) {
            self.fetch(batch, None, None).await?;
        }
        tracing::debug!(
            account = account.get(),
            messages = wanted.len(),
            "fetched older mail"
        );
        Ok(full && !wanted.is_empty())
    }

    /// Stores the message as it is now, with everything known about it.
    pub(crate) async fn fetch_message(&self, remote_id: String) -> CoreResult<()> {
        self.fetch(&[remote_id], None, None).await
    }

    pub(crate) async fn signature(&self) -> CoreResult<Option<String>> {
        self.provider
            .signature(self.account, self.tokens.clone())
            .await
    }

    pub(crate) async fn send(&self, raw: Vec<u8>, thread: Option<String>) -> CoreResult<()> {
        self.provider
            .send_message(self.account, self.tokens.clone(), raw, thread)
            .await
    }

    pub(crate) async fn change_thread(
        &self,
        thread: Thread,
        action: ThreadAction,
    ) -> CoreResult<()> {
        let newest = thread
            .messages
            .last()
            .ok_or(CoreError::NotFound("thread"))?;
        self.provider
            .change_thread(
                self.account,
                self.tokens.clone(),
                thread.remote_id,
                newest.remote_id.clone(),
                action,
            )
            .await?;
        let (account, mail, bus) = (self.account, self.mail.clone(), self.bus.clone());
        blocking(move || {
            mail.change_thread(thread.summary.id, action)?;
            bus.emit(CoreEvent::MailChanged(account));
            Ok(())
        })
        .await
    }

    pub(crate) async fn create_label(
        &self,
        name: String,
        color: Option<LabelColor>,
    ) -> CoreResult<Label> {
        let new = self
            .provider
            .create_label(self.account, self.tokens.clone(), name, color)
            .await?;
        let (account, mail, bus) = (self.account, self.mail.clone(), self.bus.clone());
        blocking(move || {
            let label = mail.add_label(account, &new)?;
            bus.emit(CoreEvent::MailChanged(account));
            Ok(label)
        })
        .await
    }

    pub(crate) async fn update_label(
        &self,
        label: Label,
        name: String,
        color: Option<LabelColor>,
    ) -> CoreResult<Label> {
        let mut new = self
            .provider
            .update_label(
                self.account,
                self.tokens.clone(),
                label.remote_id,
                name,
                color,
            )
            .await?;
        // The provider's answer may not count unread mail, which has not changed.
        new.unread_count = label.unread_count;
        let (account, mail, bus) = (self.account, self.mail.clone(), self.bus.clone());
        blocking(move || {
            let label = mail.add_label(account, &new)?;
            bus.emit(CoreEvent::MailChanged(account));
            Ok(label)
        })
        .await
    }

    pub(crate) async fn delete_label(&self, label: Label) -> CoreResult<()> {
        self.provider
            .delete_label(self.account, self.tokens.clone(), label.remote_id)
            .await?;
        let (account, mail, bus) = (self.account, self.mail.clone(), self.bus.clone());
        blocking(move || {
            mail.remove_label(account, label.id)?;
            bus.emit(CoreEvent::MailChanged(account));
            Ok(())
        })
        .await
    }

    pub(crate) async fn label_thread(
        &self,
        thread: Thread,
        label: Label,
        on: bool,
    ) -> CoreResult<()> {
        self.provider
            .label_thread(
                self.account,
                self.tokens.clone(),
                thread.remote_id,
                label.remote_id,
                on,
            )
            .await?;
        let (account, mail, bus) = (self.account, self.mail.clone(), self.bus.clone());
        blocking(move || {
            mail.label_thread(thread.summary.id, label.id, on)?;
            bus.emit(CoreEvent::MailChanged(account));
            Ok(())
        })
        .await
    }

    // Returns whether this is the account's first full sync, so all its stored mail came in
    // since the cursor and needs no second look.
    //
    // The cursor is taken before anything is listed, so no change can slip in between. A
    // resumed first sync keeps its cursor: it skips messages stored earlier, and only a
    // cursor from before then still covers what happened to them since.
    async fn begin_full(&self) -> CoreResult<bool> {
        let account = self.account;
        let stored = self.stored_state().await?;
        let first = stored.history_id.is_none();
        if first && stored.full_sync_history_id.is_some() {
            tracing::info!(account = account.get(), "resuming the full sync");
            return Ok(first);
        }
        let history_id = self
            .provider
            .current_history_id(account, self.tokens.clone())
            .await?;
        let state = self.state.clone();
        blocking(move || state.start_full_sync(account, &history_id)).await?;
        Ok(first)
    }

    async fn stored_state(&self) -> CoreResult<SyncState> {
        let (account, state) = (self.account, self.state.clone());
        blocking(move || state.get(account)).await
    }

    async fn list(&self, filter: MessageFilter) -> CoreResult<Vec<String>> {
        self.provider
            .list_messages(self.account, self.tokens.clone(), filter)
            .await
    }

    async fn missing(&self, remote_ids: Vec<String>) -> CoreResult<Vec<String>> {
        let (account, mail) = (self.account, self.mail.clone());
        blocking(move || mail.missing_messages(account, &remote_ids)).await
    }

    // Stores the messages as they are now, and deletes the ones that no longer exist.
    async fn fetch(
        &self,
        remote_ids: &[String],
        history_id: Option<String>,
        progress: Option<(usize, usize)>,
    ) -> CoreResult<()> {
        let account = self.account;
        let messages = self
            .provider
            .fetch_messages(account, self.tokens.clone(), remote_ids.to_vec())
            .await?;
        let found: HashSet<_> = messages.iter().map(|m| m.remote_id.as_str()).collect();
        let gone: Vec<_> = remote_ids
            .iter()
            .filter(|id| !found.contains(id.as_str()))
            .cloned()
            .collect();
        let batch = MessageBatch {
            messages,
            history_id,
        };
        let (mail, compose, bus) = (self.mail.clone(), self.compose.clone(), self.bus.clone());
        blocking(move || {
            if !gone.is_empty() {
                mail.delete_messages(account, &gone)?;
            }
            let ids: Vec<_> = batch.messages.iter().map(|m| m.remote_id.clone()).collect();
            let new: HashSet<_> = mail.missing_messages(account, &ids)?.into_iter().collect();
            mail.upsert_messages(account, &batch)?;
            // Only messages seen for the first time count, so a resync does not count twice.
            // Outside the mail write's transaction: a crash in between loses a few counts,
            // which only nudge autocomplete's order.
            let uses: Vec<_> = batch
                .messages
                .iter()
                .filter(|m| new.contains(&m.remote_id))
                .flat_map(contact_uses)
                .collect();
            if !uses.is_empty() {
                compose.record_contacts(account, &uses)?;
            }
            bus.emit(CoreEvent::MailChanged(account));
            if let Some((done, total)) = progress {
                bus.emit(CoreEvent::SyncProgress {
                    account,
                    done,
                    total,
                });
            }
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::error::AuthError;
    use crate::events::EventReceiver;
    use crate::model::{LabelKind, NewLabel, NewMessage, ProviderKind, Secret};
    use crate::services::fixture::{Fixture, mailbox, outcome, signed_in};
    use crate::test_support::MailCall;

    fn label(remote_id: &str, name: &str, kind: LabelKind, unread_count: i64) -> NewLabel {
        NewLabel {
            remote_id: remote_id.to_owned(),
            name: name.to_owned(),
            kind,
            unread_count,
            color: None,
        }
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

    fn fetched(calls: &[MailCall]) -> Vec<String> {
        let ids = calls.iter().filter_map(|call| match call {
            MailCall::Fetch(ids) => Some(ids.clone()),
            _ => None,
        });
        ids.flatten().collect()
    }

    fn events_until_finished(events: &mut EventReceiver) -> Vec<CoreEvent> {
        let mut seen = vec![];
        while seen
            .last()
            .is_none_or(|e| !matches!(e, CoreEvent::SyncFinished(_)))
        {
            seen.push(block_on(events.recv()).unwrap());
        }
        seen
    }

    #[test]
    fn a_full_sync_takes_the_cursor_first_then_the_inbox_then_the_rest() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.mail_provider.set_history_id("500");
        f.mail_provider.set_messages(mailbox(350));
        let mut events = f.core.events();

        block_on(f.core.sync().full_sync(account)).unwrap();

        let calls = f.mail_provider.take_calls();
        assert_eq!(
            calls[..3],
            [
                MailCall::HistoryId,
                MailCall::Labels,
                MailCall::List(INBOX_FIRST)
            ]
        );
        let inbox: Vec<_> = (0..100).map(|i| format!("m{}", i * 2)).collect();
        assert_eq!(calls[3], MailCall::Fetch(inbox));
        assert_eq!(calls[4], MailCall::List(RECENT));
        assert_eq!(fetched(&calls).len(), 350, "each message is fetched once");
        assert_eq!(f.mail.messages(account).len(), 350);

        let progress = |done| CoreEvent::SyncProgress {
            account,
            done,
            total: 350,
        };
        assert_eq!(
            events_until_finished(&mut events),
            [
                CoreEvent::SyncStarted(account),
                CoreEvent::MailChanged(account),
                CoreEvent::MailChanged(account),
                CoreEvent::MailChanged(account),
                progress(200),
                CoreEvent::MailChanged(account),
                progress(300),
                CoreEvent::MailChanged(account),
                progress(350),
                CoreEvent::SyncFinished(account),
            ]
        );

        let state = f.sync_state.get(account).unwrap();
        assert_eq!(state.history_id.as_deref(), Some("500"));
        assert_eq!(state.full_sync_history_id, None);
        assert!(state.last_full_sync_at.is_some());
    }

    #[test]
    fn an_interrupted_sync_resumes_from_its_first_cursor() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.mail_provider.set_history_id("500");
        f.mail_provider.set_messages(mailbox(350));
        f.mail_provider.go_offline_after(Some(2));

        let failed = block_on(f.core.sync().full_sync(account));
        assert!(matches!(failed, Err(CoreError::Network(_))), "{failed:?}");
        assert_eq!(f.mail.messages(account).len(), 200);
        assert_eq!(f.sync_state.get(account).unwrap().history_id, None);

        f.mail_provider.take_calls();
        f.mail_provider.go_offline_after(None);
        f.mail_provider.set_history_id("600");
        block_on(f.core.sync().full_sync(account)).unwrap();

        let calls = f.mail_provider.take_calls();
        assert!(!calls.contains(&MailCall::HistoryId));
        assert_eq!(fetched(&calls).len(), 150, "stored messages are skipped");
        assert_eq!(f.mail.messages(account).len(), 350);
        let state = f.sync_state.get(account).unwrap();
        assert_eq!(state.history_id.as_deref(), Some("500"));
    }

    #[test]
    fn an_empty_mailbox_still_finishes() {
        let f = Fixture::new();
        let account = signed_in(&f);
        f.mail_provider.set_history_id("1");
        block_on(f.core.sync().full_sync(account)).unwrap();
        let state = f.sync_state.get(account).unwrap();
        assert_eq!(state.history_id.as_deref(), Some("1"));
    }

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    /// An account whose first sync stored `messages` and ended at cursor 500.
    fn synced(f: &Fixture, messages: Vec<NewMessage>) -> AccountId {
        let account = signed_in(f);
        f.mail_provider.set_history_id("500");
        f.mail_provider.set_messages(messages);
        block_on(f.core.sync().sync(account)).unwrap();
        f.mail_provider.take_calls();
        account
    }

    fn cursor(f: &Fixture, account: AccountId) -> Option<String> {
        f.sync_state.get(account).unwrap().history_id
    }

    fn labels_of(f: &Fixture, account: AccountId, id: &str) -> Vec<String> {
        let messages = f.mail.messages(account);
        let found = messages.into_iter().find(|m| m.remote_id == id);
        found.unwrap().label_remote_ids
    }

    #[test]
    fn changes_are_applied_and_the_cursor_moves_on() {
        let f = Fixture::new();
        let mut mailbox = mailbox(5);
        let added = mailbox.remove(0);
        let account = synced(&f, mailbox.clone());

        mailbox.remove(0);
        mailbox[0].label_remote_ids = ids(&["STARRED"]);
        mailbox.insert(0, added);
        f.mail_provider.set_messages(mailbox);
        f.mail_provider.expect_changes(Some(MailChanges {
            added: ids(&["m0"]),
            relabelled: ids(&["m2"]),
            deleted: ids(&["m1", "never stored"]),
            history_id: "600".to_owned(),
        }));
        let mut events = f.core.events();
        block_on(f.core.sync().sync(account)).unwrap();

        assert_eq!(
            f.mail_provider.take_calls(),
            [
                MailCall::ChangesSince("500".to_owned()),
                MailCall::Labels,
                MailCall::Fetch(ids(&["m0", "m2"])),
            ]
        );
        assert_eq!(
            f.mail.message_ids(account).unwrap(),
            ids(&["m0", "m2", "m3", "m4"])
        );
        assert_eq!(labels_of(&f, account, "m2"), ids(&["STARRED"]));
        assert_eq!(cursor(&f, account).as_deref(), Some("600"));
        assert!(events_until_finished(&mut events).contains(&CoreEvent::MailChanged(account)));
    }

    #[test]
    fn a_pass_without_changes_announces_no_mail_and_clears_an_old_error() {
        let f = Fixture::new();
        let account = synced(&f, mailbox(3));
        f.sync_state.record_error(account, "offline").unwrap();
        f.mail_provider.set_history_id("501");
        let mut events = f.core.events();

        block_on(f.core.sync().sync(account)).unwrap();

        assert_eq!(
            f.mail_provider.take_calls(),
            [MailCall::ChangesSince("500".to_owned())]
        );
        let state = f.sync_state.get(account).unwrap();
        assert_eq!(state.history_id.as_deref(), Some("501"));
        assert_eq!(state.last_error, None);
        assert_eq!(
            events_until_finished(&mut events),
            [
                CoreEvent::SyncStarted(account),
                CoreEvent::SyncFinished(account)
            ]
        );
    }

    #[test]
    fn mail_counts_toward_its_contacts_only_the_first_time_it_is_stored() {
        let f = Fixture::new();
        let account = synced(&f, mailbox(3));
        f.mail_provider.expect_changes(Some(MailChanges {
            relabelled: ids(&["m0", "m1"]),
            history_id: "600".to_owned(),
            ..MailChanges::default()
        }));
        block_on(f.core.sync().sync(account)).unwrap();

        let contacts = f.compose.contacts(account);
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].address.email, "bob@example.com");
        assert_eq!((contacts[0].use_count, contacts[0].sent_count), (3, 0));
    }

    #[test]
    fn relabelling_mail_outside_the_sync_window_does_not_download_it() {
        let f = Fixture::new();
        let account = synced(&f, mailbox(1));
        f.mail_provider.set_messages(mailbox(3));
        f.mail_provider.expect_changes(Some(MailChanges {
            relabelled: ids(&["m0", "m2"]),
            history_id: "600".to_owned(),
            ..MailChanges::default()
        }));
        block_on(f.core.sync().sync(account)).unwrap();
        assert_eq!(fetched(&f.mail_provider.take_calls()), ids(&["m0"]));
        assert_eq!(f.mail.message_ids(account).unwrap(), ids(&["m0"]));
    }

    #[test]
    fn an_interrupted_pass_keeps_the_old_cursor_and_repeats() {
        let f = Fixture::new();
        let account = synced(&f, vec![]);
        f.mail_provider.set_messages(mailbox(150));
        let changes = MailChanges {
            added: (0..150).map(|i| format!("m{i}")).collect(),
            history_id: "600".to_owned(),
            ..MailChanges::default()
        };
        f.mail_provider.expect_changes(Some(changes.clone()));
        f.mail_provider.go_offline_after(Some(1));

        assert!(block_on(f.core.sync().sync(account)).is_err());
        assert_eq!(f.mail.messages(account).len(), 100);
        assert_eq!(cursor(&f, account).as_deref(), Some("500"));

        f.mail_provider.expect_changes(Some(changes));
        f.mail_provider.go_offline_after(None);
        block_on(f.core.sync().sync(account)).unwrap();
        assert_eq!(f.mail.messages(account).len(), 150);
        assert_eq!(cursor(&f, account).as_deref(), Some("600"));
    }

    #[test]
    fn a_message_gone_by_the_time_it_is_fetched_is_deleted() {
        let f = Fixture::new();
        let account = synced(&f, mailbox(2));
        f.mail_provider.set_messages(mailbox(1));
        f.mail_provider.expect_changes(Some(MailChanges {
            relabelled: ids(&["m1"]),
            history_id: "600".to_owned(),
            ..MailChanges::default()
        }));
        block_on(f.core.sync().sync(account)).unwrap();
        assert_eq!(f.mail.message_ids(account).unwrap(), ids(&["m0"]));
    }

    #[test]
    fn an_expired_cursor_refreshes_all_stored_mail_and_deletes_only_what_is_gone() {
        let f = Fixture::new();
        let mut mailbox = mailbox(250);
        let account = synced(&f, mailbox.clone());

        // Deleted, read elsewhere, and moved to Trash, where listings no longer show it.
        mailbox.retain(|m| m.remote_id != "m1");
        for (id, labels) in [("m2", &[][..]), ("m249", &["TRASH"])] {
            let message = mailbox.iter_mut().find(|m| m.remote_id == id).unwrap();
            message.label_remote_ids = ids(labels);
        }
        f.mail_provider.set_messages(mailbox);
        f.mail_provider.set_history_id("900");
        f.mail_provider.expect_changes(None);
        let mut events = f.core.events();
        block_on(f.core.sync().sync(account)).unwrap();

        let stored = f.mail.message_ids(account).unwrap();
        assert_eq!(stored.len(), 249);
        assert!(!stored.contains(&"m1".to_owned()));
        assert_eq!(labels_of(&f, account, "m2"), ids(&[]));
        assert_eq!(labels_of(&f, account, "m249"), ids(&["TRASH"]));
        assert_eq!(cursor(&f, account).as_deref(), Some("900"));

        let last_progress = events_until_finished(&mut events)
            .into_iter()
            .rev()
            .find_map(|e| match e {
                CoreEvent::SyncProgress { done, total, .. } => Some((done, total)),
                _ => None,
            });
        assert_eq!(last_progress, Some((250, 250)));
    }

    #[test]
    fn an_interrupted_resync_starts_over_with_a_new_cursor() {
        let f = Fixture::new();
        let account = synced(&f, mailbox(150));
        f.mail_provider.set_history_id("900");
        f.mail_provider.expect_changes(None);
        f.mail_provider.go_offline_after(Some(1));
        assert!(block_on(f.core.sync().sync(account)).is_err());
        assert_eq!(cursor(&f, account).as_deref(), Some("500"));

        f.mail_provider.take_calls();
        f.mail_provider.set_history_id("950");
        f.mail_provider.expect_changes(None);
        f.mail_provider.go_offline_after(None);
        block_on(f.core.sync().sync(account)).unwrap();
        assert_eq!(fetched(&f.mail_provider.take_calls()).len(), 150);
        assert_eq!(cursor(&f, account).as_deref(), Some("950"));
    }

    #[test]
    fn the_newest_inbox_bodies_are_prefetched_after_a_full_sync() {
        let f = Fixture::new();
        let mut messages = mailbox(150);
        messages[2].size = PREFETCH_MAX_SIZE + 1;
        for message in &messages {
            // m4 has no body to serve, which must not stop the rest.
            if message.remote_id != "m4" {
                f.mail_provider
                    .set_body(&message.remote_id, MessageBody::default());
            }
        }
        let account = signed_in(&f);
        f.mail_provider.set_messages(messages);
        block_on(f.core.sync().sync(account)).unwrap();

        let has_body = |id: &str| f.mail.get_body(account, id).unwrap().is_some();
        assert!(has_body("m0") && has_body("m98"));
        assert!(!has_body("m1"), "not in the inbox");
        assert!(!has_body("m2"), "too big");
        assert!(!has_body("m4"), "gone");
        assert!(!has_body("m100"), "not among the newest 50");
    }
}
