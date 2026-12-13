# Step 01 — Crate skeleton

## What
- An empty `paperplane-ui` library that builds GPUI on this machine.

## Why
- GPUI's first build is long and needs the right features, so it should be proven before any view code.

## What we want
- `cargo build -p paperplane-ui` succeeds with only the Xcode Command Line Tools installed.

## Algorithm

### 1. Manifest
- Depend on `gpui`, `gpui_platform`, `paperplane-core`, `futures` and `tracing`.
- Depend on `gpui` again under dev-dependencies, with the `test-support` feature.
- Depend on `paperplane-core` again under dev-dependencies, with its `test-support` feature.

### 2. Shaders
- `gpui_platform` gets `runtime_shaders` from the workspace declaration.
- Without it the build fails, because `xcrun metal` is missing on this machine.

### 3. Files
- Create `lib.rs`, `store.rs`, `bridge.rs`, `actions.rs`, `theme.rs` and `views/`.

### 4. First build
- Run `cargo build -p paperplane-ui` once with nothing but `pub fn run()`.
- Expect a long first build while GPUI compiles, and fast builds after that.
- Record in the root README how long the first build took.

### 5. No tokio here
- Do not depend on tokio in this crate, because all async work goes through core's handles.
