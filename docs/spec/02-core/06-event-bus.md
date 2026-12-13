# Step 06 — Event bus

## What
- A broadcast channel of `CoreEvent` values that tells listeners when data changed.

## Why
- The UI store must update live when core changes data, including changes the UI did not start.
- Sync and token refresh happen in the background, so polling would waste work and lag.

## What we want
- Any number of subscribers, each seeing every event in order or learning that it fell behind.

## Algorithm

### 1. Event enum
- `CounterChanged(i64)` is the only event in M0.
- `AccountsChanged` and `AccountStatusChanged(AccountId, AccountStatus)` arrive in M1.
- `SyncProgress`, `SyncFinished` and `MailChanged(AccountId)` arrive in M2.

### 2. Bus
- Wrap a `tokio::sync::broadcast::Sender<CoreEvent>` with capacity 256.
- `subscribe()` returns a receiver.
- `emit(event)` sends and ignores the error you get when nobody is listening.

### 3. Lag
- A receiver that falls behind gets `RecvError::Lagged`.
- Subscribers treat lag as "reload everything from core", never as a crash.

### 4. Runtime-neutral receiving
- `broadcast::Receiver::recv()` works on any executor, so GPUI tasks can await it directly.

### 5. Emit after commit
- Services emit an event only after the database write succeeds.
