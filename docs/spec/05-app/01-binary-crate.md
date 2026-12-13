# Step 01 — Binary crate

## What
- The `paperplane` package in `crates/app`, which builds the `paperplane` executable.

## Why
- The binary is the composition root, and the only crate allowed to depend on every layer.

## What we want
- The crate depends on core, db and ui, and holds no business logic.

## Algorithm

### 1. Manifest
- Name the package `paperplane`.
- Add a `[[bin]]` entry named `paperplane` with path `src/main.rs`.
- Depend on `paperplane-core`, `paperplane-db` and `paperplane-ui`.
- Depend on `anyhow`, `tracing`, `tracing-subscriber` and `directories`.

### 2. Error style
- Use `anyhow::Result` in `main`, with `.context("...")` on every fallible startup step.

### 3. No GPUI types here
- The app calls `paperplane_ui::run(core)` and never touches GPUI directly.
