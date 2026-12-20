# Step 03 — Embedded migrations

## What
- SQL migrations compiled into the binary and applied when the app starts.

## Why
- Users never run a migration tool, so the app upgrades its own database.

## What we want
- Opening an old database upgrades it, and opening a current one changes nothing.

## Algorithm

### 1. Embed
- Declare `const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations")`.

### 2. Run on open
- After the pool is built, take one connection and call `run_pending_migrations(MIGRATIONS)`.
- Log every applied migration name at info level.
- Fail `Database::open` if any migration fails, because the app cannot run on a half-upgraded schema.

### 3. Back up before upgrading
- Before running pending migrations on a file database, copy it to `paperplane.db.bak`.
- Signing out of any account deletes that copy.
- Skip the copy when there is nothing pending.

### 4. Migration rules
- Every migration has an `up.sql` and a working `down.sql`.
- Never edit a migration that has shipped, and add a new one instead.
- Name folders with Diesel's timestamp prefix plus a short snake_case description.

### 5. Downgrade guard
- If the database has migrations this binary does not know, refuse to open it.
- Show a message telling the user to update Paperplane.
