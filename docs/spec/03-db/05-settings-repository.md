# Step 05 — Settings repository

## What
- `DieselSettings`, the implementation of core's `SettingsRepository`.

## Why
- This is the first real adapter, and it proves the port pattern end to end.

## What we want
- `get` and `set` round-trip any `SettingKey`, and `set` overwrites an existing value.

## Algorithm

### 1. Struct
- `DieselSettings` holds a clone of the pool.

### 2. get
- Take a connection from the pool.
- Select `value` where `key = setting.as_str()`.
- Return `Ok(None)` when no row matches.

### 3. set
- Take a connection and open an immediate transaction.
- Insert the key, value and current time.
- On a key conflict, update `value` and `updated_at` instead.

### 4. Map errors
- Convert every Diesel or pool error with `From<DbError> for CoreError`.

### 5. Expose
- `Database::settings()` returns `Arc::new(DieselSettings { pool })` as `Arc<dyn SettingsRepository>`.
