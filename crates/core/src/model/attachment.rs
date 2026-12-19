//! Files that travel with a message: on a draft being written, or in a received message.

/// The most that all files on one message may have together, in bytes before encoding. It is
/// Gmail's limit for personal accounts. Encoded for mail it is about 34 MB, which still fits in
/// the 36.7 MB Gmail's API takes.
pub const MAX_ATTACHMENTS_SIZE: u64 = 25_000_000;

/// What is known about a file without its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    /// Such as `application/pdf`.
    pub mime_type: String,
    /// In bytes, before the encoding that mail needs.
    pub size: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DraftAttachmentId(i64);

impl DraftAttachmentId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// A file on a draft. Its content is a copy, so the original can be moved or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftAttachment {
    pub id: DraftAttachmentId,
    pub file: Attachment,
}

/// A file in a received message. Its content stays at the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageAttachment {
    /// Which of the message's attachment parts this is, from 0. Messages never change, so it
    /// names the part for good.
    pub position: u32,
    pub file: Attachment,
    /// The message's HTML shows it in the text, as it does a picture.
    pub inline: bool,
}
