//! Ports: the traits core needs from the outside world, implemented by other crates.
//!
//! Basically an interface for outside users what core expects.
//! It itself doesnt host impl

use std::path::PathBuf;
use std::sync::Arc;

use crate::error::CoreResult;
use crate::model::{
    Account, AccountId, AccountStatus, Attachment, Contact, ContactUse, Draft, DraftAttachment,
    DraftAttachmentId, DraftId, Label, LabelId, MessageBatch, MessageBody, MessageHeader,
    MessageKind, NewAccount, NewLabel, RichDoc, SavedDraft, Secret, SettingKey, Signature,
    SignatureId, SyncState, SystemLabel, Thread, ThreadAction, ThreadCursor, ThreadId,
    ThreadSummary, Timestamp, UpdateInfo, UpdateSupport,
};
use crate::provider::ProviderFuture;

pub trait SettingsRepository: Send + Sync {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>>;
    fn set(&self, key: SettingKey, value: &str) -> CoreResult<()>;
}

pub trait AccountRepository: Send + Sync {
    fn insert(&self, account: &NewAccount) -> CoreResult<Account>;
    fn get(&self, id: AccountId) -> CoreResult<Option<Account>>;
    fn list(&self) -> CoreResult<Vec<Account>>;
    fn update_status(&self, id: AccountId, status: AccountStatus) -> CoreResult<()>;
    fn delete(&self, id: AccountId) -> CoreResult<()>;
}

pub trait MailRepository: Send + Sync {
    fn replace_labels(&self, account: AccountId, labels: &[NewLabel]) -> CoreResult<()>;
    /// Stores one label beside the others, as `replace_labels` would, replacing the one with its
    /// remote id but keeping that one's id.
    fn add_label(&self, account: AccountId, label: &NewLabel) -> CoreResult<Label>;
    /// Forgets a label, which comes off every message. One already gone is no error.
    fn remove_label(&self, account: AccountId, label: LabelId) -> CoreResult<()>;
    fn upsert_messages(&self, account: AccountId, batch: &MessageBatch) -> CoreResult<()>;
    fn set_message_labels(
        &self,
        account: AccountId,
        message: &str,
        labels: &[String],
    ) -> CoreResult<()>;
    fn change_thread(&self, id: ThreadId, action: ThreadAction) -> CoreResult<()>;
    fn label_thread(&self, id: ThreadId, label: LabelId, on: bool) -> CoreResult<()>;
    fn delete_messages(&self, account: AccountId, remote_ids: &[String]) -> CoreResult<()>;
    fn missing_messages(
        &self,
        account: AccountId,
        remote_ids: &[String],
    ) -> CoreResult<Vec<String>>;
    fn message_ids(&self, account: AccountId) -> CoreResult<Vec<String>>;
    fn list_labels(&self, account: AccountId) -> CoreResult<Vec<Label>>;
    fn list_threads(
        &self,
        account: AccountId,
        label: LabelId,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>>;
    /// The account's threads with every word of `query` in their subject, outside Trash and
    /// Spam. Paged like `list_threads`; a query without words finds nothing.
    fn search_threads(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
        before: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>>;
    fn get_thread(&self, id: ThreadId) -> CoreResult<Option<Thread>>;
    fn newest_messages(
        &self,
        account: AccountId,
        label: SystemLabel,
        limit: u32,
    ) -> CoreResult<Vec<MessageHeader>>;
    /// When the oldest stored message under the label arrived, or `None` without one.
    fn oldest_message_at(
        &self,
        account: AccountId,
        label: LabelId,
    ) -> CoreResult<Option<Timestamp>>;
    fn get_body(&self, account: AccountId, message: &str) -> CoreResult<Option<MessageBody>>;
    fn set_body(&self, account: AccountId, message: &str, body: &MessageBody) -> CoreResult<()>;
}

pub trait ComposeRepository: Send + Sync {
    fn save_draft(&self, id: Option<DraftId>, draft: &Draft) -> CoreResult<DraftId>;
    fn get_draft(&self, id: DraftId) -> CoreResult<Option<SavedDraft>>;
    fn list_drafts(&self, account: AccountId) -> CoreResult<Vec<SavedDraft>>;
    fn delete_draft(&self, id: DraftId) -> CoreResult<()>;
    fn add_draft_attachment(
        &self,
        draft: DraftId,
        file: &Attachment,
        content: &[u8],
    ) -> CoreResult<DraftAttachment>;
    fn remove_draft_attachment(&self, id: DraftAttachmentId) -> CoreResult<()>;
    fn draft_attachment_contents(
        &self,
        draft: DraftId,
    ) -> CoreResult<Vec<(DraftAttachment, Vec<u8>)>>;
    fn list_signatures(&self) -> CoreResult<Vec<Signature>>;
    fn add_signature(
        &self,
        account: AccountId,
        name: &str,
        body: &RichDoc,
    ) -> CoreResult<SignatureId>;
    fn update_signature(&self, id: SignatureId, name: &str, body: &RichDoc) -> CoreResult<()>;
    fn set_default_signature(
        &self,
        account: AccountId,
        kind: MessageKind,
        signature: Option<SignatureId>,
    ) -> CoreResult<()>;
    fn delete_signature(&self, id: SignatureId) -> CoreResult<()>;
    fn record_contacts(&self, account: AccountId, uses: &[ContactUse]) -> CoreResult<()>;
    fn search_contacts(
        &self,
        account: AccountId,
        query: &str,
        limit: u32,
    ) -> CoreResult<Vec<Contact>>;
}

pub trait SyncStateRepository: Send + Sync {
    fn get(&self, account: AccountId) -> CoreResult<SyncState>;
    fn set_history_id(&self, account: AccountId, history_id: &str) -> CoreResult<()>;
    fn record_error(&self, account: AccountId, message: &str) -> CoreResult<()>;
    fn start_full_sync(&self, account: AccountId, history_id: &str) -> CoreResult<()>;
    fn finish_full_sync(&self, account: AccountId) -> CoreResult<()>;
}

pub trait SecretStore: Send + Sync {
    fn put(&self, account: AccountId, secret: &Secret) -> CoreResult<()>;
    fn get(&self, account: AccountId) -> CoreResult<Option<Secret>>;
    fn delete(&self, account: AccountId) -> CoreResult<()>;
}

/// Told how many bytes of a download have arrived.
pub type DownloadProgress = Arc<dyn Fn(u64) + Send + Sync>;

/// Finds new releases and gets them ready to install.
pub trait Updater: Send + Sync {
    fn support(&self) -> UpdateSupport;
    /// The newest release, or `None` when the running app is up to date.
    fn check(&self) -> ProviderFuture<Option<UpdateInfo>>;
    /// Downloads and verifies the release that the last check found.
    fn stage(
        &self,
        update: &UpdateInfo,
        progress: DownloadProgress,
    ) -> ProviderFuture<Arc<dyn StagedUpdate>>;
}

/// A verified release that only has to be put in place.
pub trait StagedUpdate: Send + Sync {
    /// What to open after a restart, or `None` when installing also opens the new version.
    fn restart_path(&self) -> Option<PathBuf>;
    /// Runs while the app quits and after core has stopped, so it has to be quick.
    fn install(&self, restart: bool) -> CoreResult<()>;
}
