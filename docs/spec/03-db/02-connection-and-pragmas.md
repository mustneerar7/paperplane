# Step 02 — Connection pool and pragmas

## What
- An r2d2 pool of `SqliteConnection`, where every connection is configured the same way.

## Why
- WAL lets the UI read while sync writes.
- `foreign_keys` is off by default in SQLite and must be on for every connection.

## What we want
- Every connection handed out has WAL, foreign keys and a busy timeout set.

## Algorithm

### 1. Connection customiser
- Implement r2d2's `CustomizeConnection` with an `on_acquire` hook.
- Run `PRAGMA foreign_keys = ON` in the hook.
- Run `PRAGMA busy_timeout = 5000` in the hook.
- Run `PRAGMA synchronous = NORMAL` in the hook, which is safe in WAL mode.

### 2. File database
- Create the parent folder if it is missing.
- Build the pool with `max_size = 4`, one writer plus readers.
- Take one connection and run `PRAGMA journal_mode = WAL`, which persists in the file.

### 3. In-memory database
- Use `:memory:` with `max_size = 1`, because each in-memory connection is a separate database.

### 4. Writes
- Funnel all writes through `conn.immediate_transaction(...)` to avoid lock upgrade deadlocks.

### 5. Errors
- Map pool and Diesel errors into `DbError`, which converts to `CoreError::Storage`.
