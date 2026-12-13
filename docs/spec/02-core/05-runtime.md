# Step 05 — Runtime

## What
- `CoreRuntime`: a small wrapper that owns one multi-thread tokio runtime.

## Why
- GPUI has its own executor, while reqwest and the Gmail stack need tokio.
- One runtime owned by core keeps tokio out of the UI crate.

## What we want
- `CoreRuntime::spawn(fut)` returns a handle that any executor can await, GPUI's included.
- Dropping the runtime shuts it down without hanging the quit.

## Algorithm

### 1. Build
- Build a multi-thread runtime with 2 worker threads named `paperplane-core`.
- Enable time and I/O drivers.

### 2. Spawn
- `spawn(fut)` creates a `futures::channel::oneshot` pair and spawns `fut` on tokio.
- The spawned task sends the result into the channel.
- Return a `CoreTask<T>` future wrapping the receiver.
- A dropped sender maps to `CoreError::Cancelled`.

### 3. Blocking work
- `spawn_blocking(f)` does the same for synchronous closures such as Diesel calls.

### 4. Shutdown
- Hold the tokio `Runtime` in an `Option`.
- On drop, take it and call `shutdown_timeout(2 seconds)`.

### 5. Never block the UI thread
- Do not use `block_on` anywhere in UI code paths.
- Use `block_on` in `app` only before the window opens, if at all.
