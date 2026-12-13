# Step 09 — Tests

## What
- GPUI tests for the store and views, using `#[gpui::test]` and `TestAppContext`.

## Why
- The store is where UI bugs hide, and GPUI can test it headless, without a real window.

## What we want
- `cargo test -p paperplane-ui` passes on CI without opening a window.

## Algorithm

### 1. Setup helper
- Build a `Core` with the in-memory settings fake from core's `test-support` feature.
- Call `init(cx, core)` inside the test context.

### 2. Store tests
- After start-up and `run_until_parked`, the counter is `Ready(0)`.
- After `increment` and `run_until_parked`, the counter is `Ready(1)`.
- An event emitted straight from core, not through the store, still updates the store.
- A failing settings fake produces `StoreEvent::Error` and leaves the old value in place.

### 3. View tests
- Opening the root view in a test window and dispatching `Increment` makes the counter read 1.
- A second `CounterView` on the same store shows the same value after one change.

### 4. Bridge caveat
- Core work runs on real tokio threads, outside GPUI's deterministic test executor.
- Tests call `cx.executor().allow_parking()`, so the test executor may wait for wake-ups from core's threads.
- Without it, GPUI's deterministic executor panics with "Your test is not deterministic".
- Tests wait with `cx.condition(&entity, predicate)`, which re-checks on every notify and fails after 3 seconds.
- `run_until_parked` alone is not enough: it does not wait for answers still on core's threads.
- This has not been flaky, so core needs no inline test mode.
