//! Domain types shared by every layer.
//!
//! Types here are small, `Clone` and `Debug`, with no framework derives, so neither the UI
//! nor the database leaks its internals to the other.

mod account;
mod attachment;
mod compose;
mod mail;
mod reply;
mod rich_edit;
mod rich_output;
mod rich_text;
mod secret;
mod setting;
mod signature;
mod time;
mod update;

pub use account::{Account, AccountId, AccountStatus, Avatar, NewAccount, ProviderKind};
pub use attachment::{
    Attachment, DraftAttachment, DraftAttachmentId, MAX_ATTACHMENTS_SIZE, MessageAttachment,
};
pub(crate) use attachment::{UNKNOWN_TYPE, is_mime_type, plain_name};
pub use compose::{
    Address, Contact, ContactUse, Draft, DraftId, ReplyContext, SavedDraft, SendCheck,
};
pub use mail::{
    Label, LabelColor, LabelId, LabelKind, MailChanges, MessageBatch, MessageBody, MessageHeader,
    MessageId, NewLabel, NewMessage, ReplyHeaders, SyncState, SystemLabel, Thread, ThreadAction,
    ThreadCursor, ThreadId, ThreadSummary,
};
pub(crate) use reply::Original;
pub use reply::{Answer, CarriedFiles, ReplyKind};
pub use rich_edit::{RunStyle, is_link_target};
pub use rich_output::ListCounter;
pub use rich_text::{Block, BlockKind, BlockRole, MAX_LIST_DEPTH, Marks, RichDoc, Run};
pub use secret::Secret;
pub use setting::{Appearance, SettingKey};
pub use signature::{MessageKind, Signature, SignatureId};
pub use time::Timestamp;
pub use update::{UpdateInfo, UpdateState, UpdateSupport};
