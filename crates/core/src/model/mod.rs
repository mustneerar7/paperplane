//! Domain types shared by every layer.
//!
//! Types here are small, `Clone` and `Debug`, with no framework derives, so neither the UI
//! nor the database leaks its internals to the other.

mod account;
mod mail;
mod secret;
mod setting;
mod time;

pub use account::{Account, AccountId, AccountStatus, Avatar, NewAccount, ProviderKind};
pub use mail::{
    Label, LabelId, LabelKind, MailChanges, MessageBatch, MessageBody, MessageHeader, MessageId,
    NewLabel, NewMessage, SyncState, SystemLabel, Thread, ThreadAction, ThreadCursor, ThreadId,
    ThreadSummary,
};
pub use secret::Secret;
pub use setting::{Appearance, SettingKey};
pub use time::Timestamp;
