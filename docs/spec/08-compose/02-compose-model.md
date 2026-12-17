# Step 02 — Compose model and schema

## What
- The core types for a message being written, and the tables that hold drafts, signatures and contacts.

## Why
- Keeping drafts in core lets them be tested without a window and saved when the app quits.
- Reply all and threading need headers that sync does not store yet.

## What we want
- A draft survives closing the app and reopens exactly as it was left.
- Every composer feature reads and writes the same types, whatever the provider.

## Algorithm

### 1. Core types
- `Address { name: Option<String>, email: String }`, parsed and printed per RFC 5322.
- `RichDoc { blocks: Vec<Block> }`, defined in step 03 and stored as JSON.
- `Draft { id, account, to, cc, bcc: Vec<Address>, subject, body: RichDoc, signature: Option<SignatureId>, reply: Option<ReplyContext> }`.
- `ReplyContext { thread_remote_id, in_reply_to, references }`, set only for reply, reply all and forward.
- `Signature { id, account, name, body: RichDoc, default_new: bool, default_reply: bool }`.

### 2. Service
- Add `ComposeService` on `Core`, next to `PreferencesService`, for save, load, discard and send.
- Run its database work with `spawn_blocking`, as `PreferencesService` does.

### 3. Migration
- Add `cc_addrs`, `reply_to`, `message_id_header` and `references` columns to `messages`, all nullable.
- Add `drafts` with `id`, `account_id`, `draft_json` and `updated_at`.
- Add `signatures` with `id`, `account_id`, `name`, `body_json`, `default_new`, `default_reply` and `updated_at`.
- Add `contacts` with `account_id`, `email`, `name`, `use_count`, `sent_count` and `last_used_at`, unique on account and email.
- Delete an account's drafts, signatures and contacts when the account is removed.

### 4. Sync
- Add Cc, Reply-To, Message-ID and References to the `metadataHeaders` the Gmail client asks for.
- Fill the new columns from those headers, and upsert every From, To and Cc address into `contacts`.
- Leave rows synced before the migration alone; step 08 fetches their headers when they are replied to.

### 5. Autosave
- Save the open draft 2 seconds after the last edit, and when the window closes with Save chosen.
- Delete the draft row once the message is sent or discarded.
