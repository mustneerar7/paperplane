# Step 05 — Initial sync

## What
- The first download of an account's recent mail.

## Why
- Users judge a mail client by how fast the first inbox appears.

## What we want
- The newest inbox page shows quickly, then the rest of the sync window fills in.
- An interrupted sync resumes without duplicates.

## Algorithm

### 1. Take the cursor first
- Call `users.getProfile` and keep its `historyId` as the starting cursor.
- Taking the cursor before listing means no change can slip between the list and the cursor.

### 2. Sync labels
- Run the label sync from step 04.

### 3. Inbox first
- Call `messages.list?labelIds=INBOX&maxResults=100` to get the newest ids.
- Fetch each id with `messages.get?format=metadata`.
- Ask for the headers `From`, `To`, `Subject` and `Date`.
- Store the batch, and emit `MailChanged` so the inbox appears.

### 4. Back-fill
- Call `messages.list?q=newer_than:90d` page by page, up to 2,000 messages.
- Skip ids already stored.
- Fetch and store in batches of 100, emitting `SyncProgress` after each batch.

### 5. Finish
- Store the cursor from step 1 as `sync_state.history_id`.
- Set `last_full_sync_at`, and emit `SyncFinished`.

### 6. Interruption
- Batches are idempotent and the cursor is saved last, so a restart just runs this step again.
