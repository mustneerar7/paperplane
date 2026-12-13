# Step 02 — Mail repository

## What
- `MailRepository` and `SyncStateRepository` ports in core, implemented with Diesel in db.

## Why
- Sync writes in large batches, and the UI reads small pages, so the API must fit both.

## What we want
- Batch upserts that are idempotent, so running the same sync twice changes nothing.

## Algorithm

### 1. Write methods
- `upsert_labels(account, labels)` adds or updates labels.
- `upsert_messages(account, batch)` adds or updates messages and their threads.
- `set_message_labels(message, labels)` replaces a message's labels.
- `delete_messages(account, remote_ids)` removes messages.

### 2. Read methods
- `list_threads(account, label, limit, before)` returns one page of a label.
- `get_thread(thread_id)` returns one thread with its messages.

### 3. Batches
- Write each batch of up to 100 messages in one immediate transaction.
- Within the transaction, write the thread rows first, then messages, then labels, then FTS rows.

### 4. Thread roll-up
- After each batch, recompute `last_message_at`, `snippet` and `unread` for the touched threads only.

### 5. Sync state
- `get(account)` returns the account's sync state.
- `set_history_id(account, id)` stores the cursor.
- `record_error(account, msg)` stores the last error.
- Store the new `history_id` in the same transaction as the batch it covers.
