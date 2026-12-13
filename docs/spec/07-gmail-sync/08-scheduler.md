# Step 08 — Sync scheduler

## What
- `SyncService` in core, which decides when each account syncs.

## Why
- Desktop apps cannot receive Gmail push notifications without Cloud Pub/Sub, so we poll gently.

## What we want
- One sync loop per active account, with no overlapping runs and clear progress events.

## Algorithm

### 1. Start
- On app start, and on `AccountsChanged`, start a loop for each `Active` account that has none.

### 2. Loop
- If the account has no `history_id`, run the initial sync.
- Otherwise, run the incremental sync.

### 3. Interval
- Wait 60 seconds while the window is focused, and 5 minutes otherwise.
- The UI reports focus to core through `core.sync().set_foreground(bool)`.

### 4. Manual refresh
- A `Refresh` action wakes the loop at once, through a `tokio::sync::Notify`.

### 5. Errors
- On a network error, keep the loop going with backoff and record `last_error`.
- On `AuthError::Expired`, stop the loop until the account is re-authorised.

### 6. Stop
- Cancel the loop on sign-out or app shutdown, using a cancellation token per account.
