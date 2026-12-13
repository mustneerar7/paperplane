# Step 01 — Mail schema

## What
- A new migration with the tables that hold mail.

## Why
- The schema decides how fast the inbox list and search can be, so it comes first.

## What we want
- Listing the 100 newest inbox threads stays under 10 ms on a mailbox of 50,000 messages.

## Algorithm

### 1. `labels` table
- Columns are `id`, `account_id`, `remote_id`, `name`, `kind` and `unread_count`.
- `kind` is `system` or `user`.
- Add `UNIQUE(account_id, remote_id)`.

### 2. `threads` table
- Columns are `id`, `account_id`, `remote_id`, `subject`, `snippet` and `last_message_at`.
- Add `unread INTEGER NOT NULL DEFAULT 0` to mark threads with unread mail.

### 3. `messages` table
- Columns are `id`, `account_id`, `thread_id`, `remote_id`, `from_addr`, `to_addrs`, `subject` and `date`.
- Add `snippet`, `size` and `has_body`.

### 4. Link and body tables
- `message_labels` has `message_id` and `label_id`, with a composite primary key.
- `bodies` has `message_id` as primary key, plus `text`, `html` and `raw_size`.
- `sync_state` has `account_id` as primary key, plus `history_id`, `last_full_sync_at` and `last_error`.

### 5. Keys and indexes
- Every child row references its parent with `ON DELETE CASCADE`.
- Add an index on `threads(account_id, last_message_at DESC)`.
- Add an index on `message_labels(label_id)`.

### 6. Search
- Create the FTS5 table `messages_fts(subject, from_addr, snippet, body)` with `content=''`.
- Fill it from the repository, not from triggers, to keep writes simple.
