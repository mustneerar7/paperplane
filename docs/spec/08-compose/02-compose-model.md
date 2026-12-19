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
- `RichDoc { blocks: Vec<Block> }` holds the data only; step 03 adds the editing operations.
- `Draft { account, to, cc, bcc: Vec<Address>, subject, body: RichDoc, reply: Option<ReplyContext> }`, with its id kept apart in `SavedDraft`.
- `ReplyContext { thread_remote_id, in_reply_to, references }`, set only for reply, reply all and forward, where a forward has no thread.
- `Contact` and `ContactUse` carry autocomplete's counts, and `ReplyHeaders` carries the headers a reply needs.
- The signature types and field arrive with step 06.

### 2. Service
- Add a `ComposeRepository` port for drafts and contacts, required by `CoreBuilder` like the others.
- Add `ComposeService` on `Core`, next to `PreferencesService`, for save, load, list, discard and contact search.
- Run its database work with `spawn_blocking`, as `PreferencesService` does.

### 3. Migration
- Add nullable `cc_addrs`, `reply_to`, `message_id_header` and `references_header` columns to `messages`.
- The last is not called `references`, since `REFERENCES` is an SQL keyword.
- Add `drafts` with one column per field, address lists as header text, and only the body as JSON.
- Keep the JSON format in the db crate, so core's types carry no serde derives.
- Add `contacts` keyed by account and lowercased address, with the address as last written, `name`, `use_count`, `sent_count` and `last_used_at`.
- Delete an account's drafts and contacts with the account, through `ON DELETE CASCADE`.

### 4. Sync
- Add Cc, Reply-To, Message-ID and References to the `metadataHeaders` the Gmail client asks for.
- Fill the new columns from those headers.
- For messages stored for the first time, count the sender of received mail and the To and Cc of sent mail in `contacts`.
- Skip drafts and invalid addresses, so neither is suggested.
- Leave rows synced before the migration alone; step 08 fetches their headers when they are replied to.

### 5. Autosave
- The service is ready for it; the window starts saving in step 09, once it has real fields.
