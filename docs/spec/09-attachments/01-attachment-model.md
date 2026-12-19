# Step 01 — Attachment model and schema

## What
- The core types for a file on a draft and a file in a received message, and the tables that hold them.

## Why
- Both sides of the module describe a file the same way, so the windows can share how they show one.
- A draft's files must be stored by the app, or a moved original would break the draft.

## What we want
- A draft reopens with the same files, in the order they were added.
- Deleting a draft, a message or an account leaves none of its files behind.

## Algorithm

### 1. Core types
- `Attachment { name: String, mime_type: String, size: i64 }` describes one file, with its size in bytes before encoding.
- `DraftAttachment { id: DraftAttachmentId, file: Attachment }` is a file on a draft.
- `MessageAttachment { position: u32, file: Attachment, inline: bool }` is a file in a received message.
- `position` counts the parts `mail-parser` lists as attachments, from 0, which names a part without a provider id.
- Add `attachments: Vec<DraftAttachment>` to `Draft`, so adding a file counts as writing.
- Have `Draft::is_empty` return false for a draft with a file.
- Add `attachments: Option<Vec<MessageAttachment>>` to `MessageBody`, where `None` means nobody has looked yet.

### 2. Where the bytes live
- Keep a draft's files in SQLite as BLOBs, in a table of their own.
- A row there goes with its draft through `ON DELETE CASCADE`, so no file can be orphaned on disk.
- The 25 MB limit from step 02 keeps the table small, and SQLite reuses the pages once a draft is sent.
- Keep no bytes of received files, since the provider still has them and step 07 downloads them when asked.

### 3. Migration
- Add `draft_attachments (id, draft_id, position, name, mime_type, size, content BLOB)`.
- Reference `drafts (id)` with `ON DELETE CASCADE`, and index `(draft_id, position)`.
- Add `message_attachments (message_id, position, name, mime_type, size, inline)` with both ids as the primary key.
- Reference `messages (id)` with `ON DELETE CASCADE`.
- Add `attachments_known BOOLEAN NOT NULL DEFAULT 0` to `bodies`, which is 0 for every body stored before this module.

### 4. Compose port
- `save_draft` keeps writing the draft's own row only, and ignores `Draft::attachments`.
- A draft is updated in place, never replaced, so saving it cannot cascade into its files.
- `get_draft` and `list_drafts` fill `attachments` without reading the `content` column.
- Add `add_draft_attachment(draft, file: &Attachment, content: &[u8]) -> DraftAttachment`, which fails with `CoreError::NotFound` for a deleted draft.
- Add `remove_draft_attachment(id)`, which succeeds even if no file has this id.
- Add `draft_attachment_contents(draft) -> Vec<(DraftAttachment, Vec<u8>)>`, in position order, for sending.

### 5. Mail port
- `set_body` replaces the message's rows in `message_attachments` when `attachments` is `Some`, and sets `attachments_known`.
- `set_body` leaves both alone when it is `None`.
- `get_body` returns `Some` with the rows when `attachments_known` is set, and `None` otherwise.
- Add the same behaviour to `InMemoryCompose` and `InMemoryMail` in `test_support.rs`.

### 6. Events
- Emit `CoreEvent::DraftsChanged` after a file is added or removed, as saving a draft does.
- Emit `CoreEvent::MailChanged` after a body's list of files is stored, as storing a body does.
