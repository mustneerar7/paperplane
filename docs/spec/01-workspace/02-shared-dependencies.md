# Step 02 — Shared dependencies

## What
- Declare every third-party crate once under `[workspace.dependencies]`.

## Why
- One version per crate across the workspace means smaller builds and no type mismatches.

## What we want
- Member crates write `name.workspace = true` and never repeat a version number.

## Algorithm

### 1. Declare the internal crates
- Add `paperplane-core`, `paperplane-db` and `paperplane-ui` as path dependencies at the root.

### 2. Declare the M0 crates
- Declare `gpui = "0.3.0"`.
- Declare `gpui_platform = "0.3.0"` with the `runtime_shaders` feature.
- Declare `tokio = "1.54"` with only the `rt-multi-thread`, `sync`, `time` and `macros` features.
- Declare `futures = "0.3"` for the executor-neutral oneshot channel.
- Declare `diesel = "2.4.1"` with `sqlite`, `r2d2` and `returning_clauses_for_sqlite_3_35`.
- Declare `diesel_migrations = "2.4.0"` with the `sqlite` feature.
- Declare `libsqlite3-sys` with `bundled`, at the version Diesel accepts.
- Declare `thiserror = "2"`, `anyhow = "1"`, `tracing = "0.1"` and `tracing-subscriber`.
- Declare `directories = "6"`.

### 3. Hold back the M1 and M2 crates
- Add `oauth2`, `reqwest`, `keyring`, `serde` and `mail-parser` only when their milestone starts.
- Note in a root comment that reqwest stays on 0.12 to match `oauth2 5.0`.

### 4. Keep features minimal
- Turn off default features where a crate offers many, starting with tokio.
- Add a feature only when a step needs it, and say which step in a comment.

### 5. Check
- Run `cargo tree -d` and confirm no duplicated major versions come from our own declarations.
