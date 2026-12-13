# Step 06 — Incremental sync

## What
- Applying only what changed since the stored `historyId`.

## Why
- Re-listing the mailbox every minute would burn quota and battery, while history calls are cheap.

## What we want
- New, deleted and relabelled messages show up locally after one history pass.

## Algorithm

### 1. Request
- Call `history.list?startHistoryId=<stored>`.
- Ask for the types `messageAdded`, `messageDeleted`, `labelAdded` and `labelRemoved`.
- Follow every page.

### 2. Apply, in history order
- For `messageAdded`, fetch the metadata and upsert the message.
- For `messageDeleted`, delete it locally.
- For `labelAdded` and `labelRemoved`, update `message_labels` and the thread roll-up.

### 3. Advance the cursor
- Store the response's top-level `historyId` in the same transaction as the last batch.

### 4. Expired cursor
- A 404 from `history.list` means the cursor is too old.
- In that case, run the initial sync again, keeping existing rows.
- Then delete local messages that the fresh listing did not return.

### 5. Announce
- Emit `MailChanged(account)` only when something actually changed.
