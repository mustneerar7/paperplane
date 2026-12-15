use super::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LabelId(i64);

impl LabelId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadId(i64);

impl ThreadId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageId(i64);

impl MessageId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabelKind {
    System,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub id: LabelId,
    pub remote_id: String,
    pub name: String,
    pub kind: LabelKind,
    pub unread_count: i64,
}

impl Label {
    /// The remote id of the label that marks a message unread. It is Gmail's; a provider
    /// without labels has to translate its own unread flag to this.
    pub const UNREAD: &'static str = "UNREAD";
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLabel {
    pub remote_id: String,
    pub name: String,
    pub kind: LabelKind,
    pub unread_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadSummary {
    pub id: ThreadId,
    /// The oldest stored message's subject.
    pub subject: String,
    /// The newest message's snippet.
    pub snippet: String,
    pub last_message_at: Timestamp,
    pub unread: bool,
}

impl ThreadSummary {
    pub fn cursor(&self) -> ThreadCursor {
        ThreadCursor {
            last_message_at: self.last_message_at,
            id: self.id,
        }
    }
}

/// Where a page of threads ended. The id separates threads that share a timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadCursor {
    pub last_message_at: Timestamp,
    pub id: ThreadId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub summary: ThreadSummary,
    /// Oldest first.
    pub messages: Vec<MessageHeader>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageHeader {
    pub id: MessageId,
    pub remote_id: String,
    pub from_addr: String,
    pub to_addrs: String,
    pub subject: String,
    pub date: Timestamp,
    pub snippet: String,
    pub size: i64,
    pub has_body: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMessage {
    pub remote_id: String,
    pub thread_remote_id: String,
    pub from_addr: String,
    pub to_addrs: String,
    pub subject: String,
    pub date: Timestamp,
    pub snippet: String,
    pub size: i64,
    pub label_remote_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageBatch {
    pub messages: Vec<NewMessage>,
    /// The cursor to store once these messages are in. Set it only on the last batch of a
    /// sync: an earlier one would make an interrupted sync skip the batches still missing.
    pub history_id: Option<String>,
}

/// How far an account has synced. All empty before its first sync.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncState {
    /// The provider's opaque cursor, such as Gmail's `historyId`.
    pub history_id: Option<String>,
    pub last_full_sync_at: Option<Timestamp>,
    pub last_error: Option<String>,
}
