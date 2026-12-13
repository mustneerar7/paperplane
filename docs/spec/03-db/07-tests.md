# Step 07 — Tests

## What
- Integration tests for the db crate against real SQLite.

## Why
- SQL mistakes only show up against a real engine, and bundled SQLite makes that cheap.

## What we want
- `cargo test -p paperplane-db` passes in under a few seconds with no leftover files.

## Algorithm

### 1. In-memory tests
- Migrations apply cleanly to an empty database.
- Settings `get` on a missing key returns `None`.
- Settings `set` twice keeps the last value.

### 2. File tests in a temp folder
- Opening twice runs migrations only once.
- `journal_mode` reads back as `wal`.
- `foreign_keys` reads back as 1 on every pooled connection.
- A value written, the pool dropped and the file reopened is still there.

### 3. Feature checks
- Creating an FTS5 virtual table succeeds, which proves FTS5 is compiled in for later search.
- An upsert with `RETURNING` works on the bundled SQLite.

### 4. Migration checks
- Running every `down.sql` in reverse, then every `up.sql` again, ends at the same schema.

### 5. Helpers
- Use `tempfile` as a dev-dependency for the temp folders.
