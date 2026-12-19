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
- Keep a copy of each draft file in the `attachments` folder beside `paperplane.db`, which the db crate owns.
- Give each copy a random name, since SQLite reuses the ids of deleted rows and a picked name must never become a path.
- Write and sync the copy before adding its row, and delete the row before its copy.
- A crash can then only leave a copy without a row, which the db crate deletes when it opens the database.
- Delete the copies when their draft or account goes, since `ON DELETE CASCADE` removes only the rows.
- Keep the content in memory for an in-memory database, so tests leave no files.
- Keep no bytes of received files, since the provider still has them and step 07 downloads them when asked.

### 3. Migration
- Add `draft_attachments (id, draft_id, position, name, mime_type, size, file)`, where `file` names the copy.
- Reference `drafts (id)` with `ON DELETE CASCADE`, and index `(draft_id, position)`.
- Add `message_attachments (message_id, position, name, mime_type, size, inline)` with both ids as the primary key.
- Reference `messages (id)` with `ON DELETE CASCADE`.
- Add `attachments_known BOOLEAN NOT NULL DEFAULT 0` to `bodies`, which is 0 for every body stored before this module.

### 4. Compose port
- `save_draft` keeps writing the draft's own row only, and ignores `Draft::attachments`.
- A draft is updated in place, never replaced, so saving it cannot cascade into its files.
- `get_draft` and `list_drafts` fill `attachments` without reading any copy.
- Add `add_draft_attachment(draft, file: &Attachment, content: &[u8]) -> DraftAttachment`, which fails with `CoreError::NotFound` for a deleted draft.
- Add `remove_draft_attachment(id)`, which succeeds even if no file has this id.
- Add `draft_attachment_contents(draft) -> Vec<(DraftAttachment, Vec<u8>)>`, in position order, for sending.
- It fails with `CoreError::AttachmentMissing` when a copy is gone, so a message never goes out without its file.

### 5. Mail port
- `set_body` replaces the message's rows in `message_attachments` when `attachments` is `Some`, and sets `attachments_known`.
- `set_body` leaves both alone when it is `None`.
- `get_body` returns `Some` with the rows when `attachments_known` is set, and `None` otherwise.
- Add the same behaviour to `InMemoryCompose` and `InMemoryMail` in `test_support.rs`.

### 6. Events
- Step 02's service calls emit `CoreEvent::DraftsChanged` after a file is added or removed, as saving a draft does.
- Storing a body's list of files emits nothing, since `MailService::body` returns the list with the body.
