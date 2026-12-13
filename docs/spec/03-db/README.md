# Module 03 — Database (`paperplane-db`)

## What we are building
- The SQLite storage layer, built on Diesel 2.4 with a bundled SQLite.
- Repositories that implement core's ports and return core domain types.

## Why
- Mail clients are mostly local data, and SQLite gives fast queries, FTS5 search and offline use.
- Diesel checks queries against the schema at compile time and embeds migrations in the binary.
- Bundled SQLite means the same SQLite version and features on every machine.

## What we want
- `Database::open(path)` creates or upgrades the file, applies pragmas and runs migrations.
- `Database::open_in_memory()` gives tests the same behaviour without touching disk.
- Only this crate knows table names, Diesel types or SQL.

## Public API
- `Database` is a `Clone` handle around an r2d2 pool.
- `Database::settings()` returns `Arc<dyn SettingsRepository>`.
- `Database::accounts()` returns `Arc<dyn AccountRepository>` from M1.
- `DbError` stays inside the crate and converts to `CoreError::Storage` at the boundary.

## Steps
- [01 — Crate skeleton](01-crate-skeleton.md)
- [02 — Connection pool and pragmas](02-connection-and-pragmas.md)
- [03 — Embedded migrations](03-migrations.md)
- [04 — Schema v1](04-schema-v1.md)
- [05 — Settings repository](05-settings-repository.md)
- [06 — Accounts repository (M1)](06-accounts-repository.md)
- [07 — Tests](07-tests.md)
