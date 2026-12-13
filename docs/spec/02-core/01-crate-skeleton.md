# Step 01 — Crate skeleton

## What
- An empty `paperplane-core` library with its modules declared.

## Why
- Fixing the module layout first keeps later steps to "fill the file" work.

## What we want
- The crate compiles with no warnings, and `cargo tree -p paperplane-core` shows no gpui or diesel.

## Algorithm

### 1. Manifest
- Depend on `tokio`, `futures`, `thiserror` and `tracing`, all from the workspace.
- Add no other dependencies in this step.

### 2. Modules
- Create `error.rs`, `model/mod.rs`, `ports.rs`, `runtime.rs`, `events.rs` and `services/mod.rs`.
- Declare them in `lib.rs`, and re-export only the types other crates need.

### 3. Crate docs
- Write a crate-level doc comment that states the layer rule in one sentence.

### 4. Guard the boundary
- Add a CI step that fails if `cargo tree -p paperplane-core` mentions `gpui` or `diesel`.
