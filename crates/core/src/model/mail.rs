use super::{AccountId, MessageAttachment, Timestamp};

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
    /// The color the provider shows the label in, as `#rrggbb`.
    pub color: Option<String>,
}

impl Label {
    pub fn system(&self) -> Option<SystemLabel> {
        match self.kind {
            LabelKind::System => SystemLabel::from_remote_id(&self.remote_id),
            LabelKind::User => None,
        }
    }

    /// False for system labels Paperplane gives no meaning to, such as Gmail's `CATEGORY_*`,
    /// and for Unread, which the list already shows on each thread.
    pub fn in_sidebar(&self) -> bool {
        match self.kind {
            LabelKind::User => true,
            LabelKind::System => self.system().is_some_and(|l| l != SystemLabel::Unread),
        }
    }
}

/// The system labels Paperplane knows. Their remote ids are Gmail's; a provider without
/// labels has to translate its own folders and flags to these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemLabel {
    Inbox,
    Sent,
    Draft,
    Trash,
    Spam,
    Starred,
    Important,
    Unread,
}

impl SystemLabel {
    const ALL: [Self; 8] = [
        Self::Inbox,
        Self::Sent,
        Self::Draft,
        Self::Trash,
        Self::Spam,
        Self::Starred,
        Self::Important,
        Self::Unread,
    ];

    pub fn remote_id(self) -> &'static str {
        match self {
            Self::Inbox => "INBOX",
            Self::Sent => "SENT",
            Self::Draft => "DRAFT",
            Self::Trash => "TRASH",
            Self::Spam => "SPAM",
            Self::Starred => "STARRED",
            Self::Important => "IMPORTANT",
            Self::Unread => "UNREAD",
        }
    }

    pub fn from_remote_id(remote_id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.remote_id() == remote_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThreadAction {
    Archive,
    Trash,
    Restore,
    Star,
    Unstar,
    MarkRead,
    MarkUnread,
}

impl ThreadAction {
    /// The label the newest message gets. For `Trash` and `Restore`, every message gets it.
    pub fn adds(self) -> Option<SystemLabel> {
        match self {
            Self::Trash => Some(SystemLabel::Trash),
            Self::Restore => Some(SystemLabel::Inbox),
            Self::Star => Some(SystemLabel::Starred),
            Self::MarkUnread => Some(SystemLabel::Unread),
            Self::Archive | Self::Unstar | Self::MarkRead => None,
        }
    }

    /// The label every message loses.
    pub fn removes(self) -> Option<SystemLabel> {
        match self {
            Self::Archive | Self::Trash => Some(SystemLabel::Inbox),
            Self::Restore => Some(SystemLabel::Trash),
            Self::Unstar => Some(SystemLabel::Starred),
            Self::MarkRead => Some(SystemLabel::Unread),
            Self::Star | Self::MarkUnread => None,
        }
    }

    pub fn relabel(self, labels: &mut Vec<String>, is_newest: bool) {
        if let Some(label) = self.removes() {
            labels.retain(|id| id != label.remote_id());
        }
        if let Some(label) = self.adds()
            && (is_newest || matches!(self, Self::Trash | Self::Restore))
            && !labels.iter().any(|id| id == label.remote_id())
        {
            labels.push(label.remote_id().to_owned());
        }
    }

    pub fn leaves(self, label: SystemLabel) -> bool {
        match self {
            Self::Trash => label != SystemLabel::Trash,
            _ => self.removes() == Some(label),
        }
    }
}

/// A color a new label can have. Gmail takes only colors from its own palette, each as a
/// background with the text color that reads on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LabelColor {
    pub background: &'static str,
    pub text: &'static str,
}

impl LabelColor {
    pub const PALETTE: [Self; 8] = [
        Self::new("#fb4c2f", "#ffffff"),
        Self::new("#ffad47", "#ffffff"),
        Self::new("#fad165", "#000000"),
        Self::new("#16a766", "#ffffff"),
        Self::new("#43d692", "#ffffff"),
        Self::new("#4a86e8", "#ffffff"),
        Self::new("#a479e2", "#ffffff"),
        Self::new("#f691b3", "#ffffff"),
    ];

    const fn new(background: &'static str, text: &'static str) -> Self {
        Self { background, text }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLabel {
    pub remote_id: String,
    pub name: String,
    pub kind: LabelKind,
    pub unread_count: i64,
    /// As `#rrggbb`.
    pub color: Option<String>,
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
    pub starred: bool,
    /// Who the newest message that the account did not write is from, as its From header says.
    /// Empty when the account wrote them all.
    pub sender: String,
    /// Who the newest message is to, as its To header says.
    pub recipients: String,
    /// Every label any of its messages has.
    pub labels: Vec<LabelId>,
    /// Whether any of its messages has files attached.
    pub has_attachments: bool,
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
    pub account: AccountId,
    pub remote_id: String,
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
    pub reply_headers: Option<ReplyHeaders>,
}

/// The headers a reply or reply-all needs from the message it answers. Each is the header's
/// raw value, or empty when the message has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplyHeaders {
    pub cc_addrs: String,
    pub reply_to: String,
    pub message_id: String,
    pub references: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageBody {
    pub text: String,
    pub html: Option<String>,
    pub raw_size: i64,
    pub attachments: Option<Vec<MessageAttachment>>,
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
    pub reply_headers: ReplyHeaders,
    /// Whether files are attached. Where the provider only gives the message's outline, as Gmail
    /// does for its list, this is a good guess from that.
    pub has_attachments: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageBatch {
    pub messages: Vec<NewMessage>,
    /// The cursor to store once these messages are in. Set it only on the last batch of a
    /// sync: an earlier one would make an interrupted sync skip the batches still missing.
    pub history_id: Option<String>,
}

/// What changed in a mailbox since a cursor. Messages are named by remote id, each in one
/// list only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailChanges {
    /// New to the mailbox, or moved back to the inbox.
    pub added: Vec<String>,
    /// Got or lost any other label, read and unread included.
    pub relabelled: Vec<String>,
    pub deleted: Vec<String>,
    /// The cursor to continue from once these changes are stored.
    pub history_id: String,
}

impl MailChanges {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.relabelled.is_empty() && self.deleted.is_empty()
    }
}

/// How far an account has synced. All empty before its first sync.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncState {
    /// The provider's opaque cursor, such as Gmail's `historyId`.
    pub history_id: Option<String>,
    /// Where the full sync now under way began. `None` when none is unfinished.
    pub full_sync_history_id: Option<String>,
    pub last_full_sync_at: Option<Timestamp>,
    pub last_error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(remote_id: &str, kind: LabelKind) -> Label {
        Label {
            id: LabelId::new(1),
            remote_id: remote_id.to_owned(),
            name: remote_id.to_owned(),
            kind,
            unread_count: 0,
            color: None,
        }
    }

    #[test]
    fn every_system_label_maps_back_from_its_remote_id() {
        for system in SystemLabel::ALL {
            let label = label(system.remote_id(), LabelKind::System);
            assert_eq!(label.system(), Some(system));
            assert_eq!(label.in_sidebar(), system != SystemLabel::Unread);
        }
    }

    #[test]
    fn an_action_adds_to_the_newest_message_and_removes_from_every_one() {
        let relabel = |action: ThreadAction, labels: &[&str], is_newest| {
            let mut labels = labels.iter().map(|l| (*l).to_owned()).collect();
            action.relabel(&mut labels, is_newest);
            labels
        };
        assert_eq!(relabel(ThreadAction::Star, &["INBOX"], false), ["INBOX"]);
        let starred = ["INBOX", "STARRED"];
        assert_eq!(relabel(ThreadAction::Star, &["INBOX"], true), starred);
        assert_eq!(relabel(ThreadAction::Star, &starred, true), starred);
        assert_eq!(relabel(ThreadAction::Unstar, &starred, false), ["INBOX"]);
        assert_eq!(relabel(ThreadAction::Archive, &starred, false), ["STARRED"]);
        assert_eq!(relabel(ThreadAction::Trash, &["INBOX"], false), ["TRASH"]);
        assert_eq!(relabel(ThreadAction::Restore, &["TRASH"], false), ["INBOX"]);
    }

    #[test]
    fn categories_stay_out_of_the_sidebar_and_user_labels_do_not() {
        let category = label("CATEGORY_PROMOTIONS", LabelKind::System);
        assert_eq!(category.system(), None);
        assert!(!category.in_sidebar());

        let user = label("Label_7", LabelKind::User);
        assert_eq!(user.system(), None);
        assert!(user.in_sidebar());
    }
}
