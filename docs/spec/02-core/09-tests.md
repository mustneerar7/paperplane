# Step 09 — Tests

## What
- Unit tests for core that use in-memory fakes only.

## Why
- Core holds the logic, so it should have the most tests, and they should run in milliseconds.

## What we want
- `cargo test -p paperplane-core` passes with no disk, network or window.

## Algorithm

### 1. Runtime tests
- `spawn` delivers a value.
- A dropped task yields `Cancelled`.
- Shutdown finishes within the timeout.

### 2. Event bus tests
- Two subscribers both receive one emit.
- A slow subscriber gets `Lagged` and does not panic.

### 3. Counter tests
- The value starts at 0 with empty settings.
- Increment, then decrement, gives back the start value.
- 100 concurrent increments give exactly 100.
- Every change emits exactly one `CounterChanged` carrying the new value.
- A corrupt stored value resets to 0.

### 4. Builder tests
- Building without the settings port returns an error.
