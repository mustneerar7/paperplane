# Step 04 — Ports

## What
- The traits core needs from the outside world, implemented by other crates.

## Why
- Core can run with in-memory fakes in tests and with real adapters in the app.

## What we want
- Synchronous, object-safe traits that `app` hands to core as `Arc<dyn Trait>`.

## Algorithm

### 1. Settings port (M0)
- Define `SettingsRepository` with `get(key) -> CoreResult<Option<String>>`.
- Add `set(key, value) -> CoreResult<()>`.

### 2. Account port (M1)
- Define `AccountRepository` with `insert`, `get`, `list`, `update_status` and `delete`.

### 3. Secret port (M1)
- Define `SecretStore` with `put(account_id, secret)`, `get(account_id)` and `delete(account_id)`.
- Wrap secret values in a type whose `Debug` prints `***`.

### 4. Mail ports (M2)
- Add `MailRepository` and `SyncStateRepository` when M2 starts, not before.

### 5. Why synchronous
- Diesel and the Keychain are blocking, so the traits are honestly blocking.
- Services call ports inside `spawn_blocking`, which keeps runtime threads free.

### 6. In-memory fakes
- Provide `InMemorySettings` behind a `test-support` feature, for tests in core and ui.
