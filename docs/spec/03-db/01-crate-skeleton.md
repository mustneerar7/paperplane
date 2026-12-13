# Step 01 — Crate skeleton

## What
- An empty `paperplane-db` library, set up for Diesel.

## Why
- Diesel needs a schema file, a migrations folder and a build hint before any query compiles.

## What we want
- The crate compiles, and a new migration file triggers a rebuild on its own.

## Algorithm

### 1. Manifest
- Depend on `paperplane-core`, `diesel`, `diesel_migrations`, `libsqlite3-sys`, `thiserror` and `tracing`.
- Use `libsqlite3-sys` only to turn on `bundled`, and never import it.

### 2. Files
- Create `src/lib.rs`, `src/pool.rs`, `src/schema.rs`, `src/models.rs` and `src/repo/`.
- Create `migrations/` at the crate root.
- Add `diesel.toml` that points `print_schema.file` at `src/schema.rs`.

### 3. Build script
- Add `build.rs` that prints `cargo:rerun-if-changed=migrations`.
- This matters because `embed_migrations!` does not notice new migration folders by itself.

### 4. Diesel CLI, for developers only
- Install it with `cargo install diesel_cli --no-default-features --features sqlite-bundled`.
- Use it only to create migrations and regenerate `schema.rs`, never at runtime.
