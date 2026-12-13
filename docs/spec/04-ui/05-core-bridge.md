# Step 05 — Core bridge

## What
- How the store awaits core work and listens to core events from GPUI's executor.

## Why
- Core runs on tokio while GPUI has its own executor, and the two must never block each other.

## What we want
- No UI frame waits on I/O, and every core result lands in the store on the main thread.

## Algorithm

### 1. Calling a service
- Get a `CoreTask` from core, for example `core.counter().increment()`.
- Start `cx.spawn(async move |this, cx| { ... })` from the store.
- Inside, await the `CoreTask`, which is a oneshot and is safe on any executor.
- Call `this.update(cx, |store, cx| ...)` to apply the result.
- Call `.detach()` on fire-and-forget commands.

### 2. Handling the result
- On `Ok(value)`, call `apply_counter`.
- On `Err(e)`, call `apply_error(e.user_message())`.
- If `this.update` fails because the store is gone, drop the result quietly.

### 3. Event pump
- In `AppStore::init`, take `core.events()` to get a broadcast receiver.
- Spawn a loop with `cx.spawn` that awaits `rx.recv()`.
- On `CounterChanged(v)`, call `apply_counter(v)`.
- On `Lagged`, re-fetch every piece of state the store holds.
- On `Closed`, end the loop.
- Store the resulting `Task` in `_events` so it stops when the store drops.

### 4. Helper
- Write `fn run_core<T>(cx, task, on_ok)` in `bridge.rs` so each command is three lines.

### 5. Forbidden
- Never call blocking or `block_on` code inside `render` or inside an `update` closure.
