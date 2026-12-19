//! Ports: the traits core needs from the outside world, implemented by other crates.
//!
//! The traits are synchronous because Diesel and the Keychain are blocking. Services call
//! them inside `spawn_blocking`, which keeps runtime threads free. Each port is object safe,
//! and `app` hands it to core as an `Arc<dyn Trait>`.

use crate::error::CoreResult;
use crate::model::{
    Account, AccountId, AccountStatus, Attachment, Contact, ContactUse, Draft, DraftAttachment,
    DraftAttachmentId, DraftId, Label, LabelId, MessageBatch, MessageBody, MessageHeader,
    MessageKind, NewAccount, NewLabel, RichDoc, SavedDraft, Secret, SettingKey, Signature,
    SignatureId, SyncState, SystemLabel, Thread, ThreadAction, ThreadCursor, ThreadId,
    ThreadSummary,
};

/// Key-value storage for app settings.
pub trait SettingsRepository: Send + Sync {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>>;
    fn set(&self, key: SettingKey, value: &str) -> CoreResult<()>;
}

/// Storage for signed-in accounts.
pub trait AccountRepository: Send + Sync {
    /// Inserts the account, or updates it if the same provider and email already exist,
    /// so signing in again refreshes the stored record.
    fn insert(&self, account: &NewAccount) -> CoreResult<Account>;
    fn get(&self, id: AccountId) -> CoreResult<Option<Account>>;
    /// Every account, oldest first.
    fn list(&self) -> CoreResult<Vec<Account>>;
    /// Fails with `CoreError::NotFound` if no account has this id.
    fn update_status(&self, id: AccountId, status: AccountStatus) -> CoreResult<()>;
    /// Succeeds even if no account has this id.
    fn delete(&self, id: AccountId) -> CoreResult<()>;
}

/// Storage for synced mail. Every write is one transaction and safe to repeat.
pub trait MailRepository: Send + Sync {
    /// Adds and updates these labels, and deletes the account's others.
    fn replace_labels(&self, account: AccountId, labels: &[NewLabel]) -> CoreResult<()>;
    /// The write lock is held for the whole batch, so keep batches to about 100 messages.
    fn upsert_messages(&self, account: AccountId, batch: &MessageBatch) -> CoreResult<()>;
    /// Replaces the labels of one message. Both it and the labels are named by remote id.
    /// Fails with `CoreError::NotFound` if the message is not stored.
    fn set_message_labels(
        &self,
        account: AccountId,
        message: &str,
        labels: &[String],
    ) -> CoreResult<()>;
    /// Changes the labels of a thread's messages as `action` says. Fails with
    /// `CoreError::NotFound` if the thread is not stored.
    fn change_thread(&self, id: ThreadId, action: ThreadAction) -> CoreResult<()>;
    /// Ignores ids that are not stored.
    fn delete_messages(&self, account: AccountId, remote_ids: &[String]) -> CoreResult<()>;

    /// The `remote_ids` that are not stored, in the same order.
    fn missing_messages(
        &self,
        account: AccountId,
        remote_ids: &[String],
    ) -> CoreResult<Vec<String>>;
    /// The remote id of every stored message, newest first.
    fn message_ids(&self, account: AccountId) -> CoreResult<Vec<String>>;
    fn list_labels(&self, account: AccountId) -> CoreResult<Vec<Label>>;
    /// Threads with a message under `label`, newest first, continuing after `before`.
    /// Messages in Spam or Trash count only under those two labels.
    fn list_threads(
        &self,
        account: AccountId,
        label: LabelId,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>>;
    fn get_thread(&self, id: ThreadId) -> CoreResult<Option<Thread>>;
    /// The newest messages under `label`, newest first.
    fn newest_messages(
        &self,
        account: AccountId,
        label: SystemLabel,
        limit: u32,
    ) -> CoreResult<Vec<MessageHeader>>;

    /// `None` until the body of this message has been stored.
    fn get_body(&self, account: AccountId, message: &str) -> CoreResult<Option<MessageBody>>;
    /// Stores a body and makes its text searchable. A body whose attachments are `None`
    /// keeps the list stored before. Fails with `CoreError::NotFound` if the message is not
    /// stored.
    fn set_body(&self, account: AccountId, message: &str, body: &MessageBody) -> CoreResult<()>;
}

/// Storage for messages being written, signatures, and the contacts autocomplete suggests.
pub trait ComposeRepository: Send + Sync {
    /// Stores a new draft, or replaces the one with this id. Ignores the draft's attachments,
    /// which have methods of their own. Fails with `CoreError::NotFound` if `id` names a draft
    /// that was deleted.
    fn save_draft(&self, id: Option<DraftId>, draft: &Draft) -> CoreResult<DraftId>;
    fn get_draft(&self, id: DraftId) -> CoreResult<Option<SavedDraft>>;
    /// The account's drafts, most recently saved first.
    fn list_drafts(&self, account: AccountId) -> CoreResult<Vec<SavedDraft>>;
    /// Deletes the draft with its files. Succeeds even if no draft has this id.
    fn delete_draft(&self, id: DraftId) -> CoreResult<()>;

    /// Puts a file after the draft's others. Fails with `CoreError::NotFound` if the draft was
    /// deleted.
    fn add_draft_attachment(
        &self,
        draft: DraftId,
        file: &Attachment,
        content: &[u8],
    ) -> CoreResult<DraftAttachment>;
    /// Succeeds even if no file has this id.
    fn remove_draft_attachment(&self, id: DraftAttachmentId) -> CoreResult<()>;
    /// The draft's files with their content, in the order they were added. Empty if no draft
    /// has this id. Fails with `CoreError::AttachmentMissing` if a file's content is gone.
    fn draft_attachment_contents(
        &self,
        draft: DraftId,
    ) -> CoreResult<Vec<(DraftAttachment, Vec<u8>)>>;

    /// Every signature, by account and then in the order they were added.
    fn list_signatures(&self) -> CoreResult<Vec<Signature>>;
    /// Stores a new signature. An account's first one becomes its default for every kind of
    /// message.
    fn add_signature(
        &self,
        account: AccountId,
        name: &str,
        body: &RichDoc,
    ) -> CoreResult<SignatureId>;
    /// Fails with `CoreError::NotFound` if the signature was deleted.
    fn update_signature(&self, id: SignatureId, name: &str, body: &RichDoc) -> CoreResult<()>;
    /// Makes `signature` the account's only default for this kind of message, or leaves the
    /// account without one for `None`.
    fn set_default_signature(
        &self,
        account: AccountId,
        kind: MessageKind,
        signature: Option<SignatureId>,
    ) -> CoreResult<()>;
    /// Succeeds even if no signature has this id.
    fn delete_signature(&self, id: SignatureId) -> CoreResult<()>;

    /// Counts each use, and keeps the newest display name and time seen.
    fn record_contacts(&self, account: AccountId, uses: &[ContactUse]) -> CoreResult<()>;
    /// Contacts whose address, name or any word of the name starts with `query`, ignoring
    /// case: people the user has sent to first, then by use count, then most recent.
    fn search_contacts(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
    ) -> CoreResult<Vec<Contact>>;
}

/// Storage for each account's sync progress.
pub trait SyncStateRepository: Send + Sync {
    fn get(&self, account: AccountId) -> CoreResult<SyncState>;
    /// Also clears the last error, since a new cursor means the sync worked.
    fn set_history_id(&self, account: AccountId, history_id: &str) -> CoreResult<()>;
    fn record_error(&self, account: AccountId, message: &str) -> CoreResult<()>;
    /// Remembers the cursor a full sync begins at, so an interrupted one can resume.
    fn start_full_sync(&self, account: AccountId, history_id: &str) -> CoreResult<()>;
    /// Makes the cursor the full sync began at the current one, and notes the time.
    fn finish_full_sync(&self, account: AccountId) -> CoreResult<()>;
}

/// The OS secret store, holding each account's refresh token. Tokens never go in SQLite.
///
/// Calls can block on a system prompt, such as a locked Keychain, so services always make
/// them inside `spawn_blocking`.
pub trait SecretStore: Send + Sync {
    fn put(&self, account: AccountId, secret: &Secret) -> CoreResult<()>;
    fn get(&self, account: AccountId) -> CoreResult<Option<Secret>>;
    fn delete(&self, account: AccountId) -> CoreResult<()>;
}
