# Step 03 — Lints and build profiles

## What
- Shared lint rules and build profiles tuned for a GPUI app.

## Why
- Lints catch layer leaks and sloppy error handling early.
- Unoptimised GPUI renders slowly, so dependencies need some optimisation even in dev.

## What we want
- Every crate opts into the workspace lints, and dev builds stay quick to compile and smooth to run.

## Algorithm

### 1. Workspace lints
- Under `[workspace.lints.rust]`, set `unsafe_code = "deny"` and `unused_must_use = "deny"`.
- Under `[workspace.lints.clippy]`, warn on the `all` group.
- Also warn on `dbg_macro`, `todo`, `unwrap_used` and `print_stdout`.
- Allow `unwrap_used` in tests with a crate-level `cfg_attr(test, allow(...))`.

### 2. Opt every crate in
- Add `[lints] workspace = true` to each crate's manifest.

### 3. Dev profile
- Set `[profile.dev] debug = "line-tables-only"` to shrink debug info and link faster.
- Set `[profile.dev.package."*"] opt-level = 1` so GPUI and SQLite run smoothly in debug.
- Keep our own crates at `opt-level = 0` for fast rebuilds.

### 4. Release profile
- Set `lto = "thin"`, `codegen-units = 1` and `strip = "debuginfo"`.
- Keep `panic = "unwind"` so a panicking background task cannot kill the whole app.

### 5. Check
- Run `cargo clippy --workspace --all-targets -- -D warnings` and expect it to pass.
