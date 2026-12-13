# Step 07 — Core facade and counter service

## What
- `Core`, the single cloneable handle the UI holds.
- `CounterService`, the first real service.

## Why
- The counter is a stand-in for mail data that goes all the way through every layer.

## What we want
- `core.counter().increment()` writes to settings, emits `CounterChanged` and returns the new value.

## Algorithm

### 1. Core facade
- `Core` is `Clone` and holds `Arc<Inner>` with the runtime, the bus and every port.
- `CoreBuilder::new(runtime)` gets `.settings(arc)` and later `.accounts(arc)` and `.secrets(arc)`.
- `build()` fails with a clear error if a required port is missing.
- Accessors return services, and `core.events()` returns a bus receiver.

### 2. Counter service API
- `get() -> CoreTask<CoreResult<i64>>` reads the value.
- `increment() -> CoreTask<CoreResult<i64>>` adds one.
- `decrement() -> CoreTask<CoreResult<i64>>` takes one away.

### 3. Read
- On the blocking pool, read `SettingKey::Counter` from the settings port.
- Parse it as `i64`, using 0 when the key is missing.

### 4. Change
- Run read, add and write together on the blocking pool.
- Hold a `std::sync::Mutex` inside the blocking closure across the read and write so two clicks cannot lose an update.
- Emit `CounterChanged(new)` after the write succeeds.
- Return the new value.

### 5. Errors
- A value that does not parse resets the counter to 0 and logs a warning.
