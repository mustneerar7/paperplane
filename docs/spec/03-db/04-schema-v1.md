# Step 04 — Schema v1

## What
- The first migration: a settings table for M0 and an accounts table ready for M1.

## Why
- The counter needs a home now.
- Creating the accounts table in the first migration avoids a trivial second one right away.

## What we want
- `schema.rs` matches the migration, and the Diesel models compile against it.

## Algorithm

### 1. `settings` table
- `key TEXT PRIMARY KEY NOT NULL` holds the setting name.
- `value TEXT NOT NULL` holds the setting value.
- `updated_at INTEGER NOT NULL` holds unix milliseconds.

### 2. `accounts` table
- `id INTEGER PRIMARY KEY` holds the account id.
- `provider TEXT NOT NULL` holds a value such as `gmail`.
- `email TEXT NOT NULL`, with `UNIQUE(provider, email)`.
- `display_name TEXT` holds the name shown in the UI.
- `scopes TEXT NOT NULL` holds the granted scopes, separated by spaces.
- `status TEXT NOT NULL DEFAULT 'active'` holds the account state.
- `created_at INTEGER NOT NULL` and `updated_at INTEGER NOT NULL` hold times.

### 3. What is not stored
- No tokens or secrets go in any table, because they live in the Keychain.

### 4. Generate the schema
- Run `diesel migration run` against a scratch database file.
- Run `diesel print-schema > src/schema.rs`.
- Commit `schema.rs` so the build never needs the CLI.

### 5. Models
- Add `Queryable` and `Selectable` structs for reads.
- Add `Insertable` structs for writes.
- Keep these models private, and convert them to core types in the repositories.

### 6. Later tables
- Mail tables come in module 07 as new migrations, never by editing this one.
