# Step 05 — M0 acceptance

## What
- The checklist that says the scaffold is done.

## Why
- A clear finish line stops the scaffold from turning into the whole app.

## What we want
- Every item below passes on this Mac, and CI is green.

## Checks

### 1. Build
- `cargo build` at the root succeeds with only the Xcode Command Line Tools.
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- `cargo test --workspace` passes.

### 2. Run
- `cargo run -p paperplane` opens a window titled "Paperplane" that says "Hello, world".
- The counter shows 0 on first launch.
- Clicking + three times shows 3, with no visible delay.
- The up and down arrows change the value while the window is focused.
- `cmd-q` and the menu's Quit item both exit cleanly.

### 3. Persist
- After relaunching, the counter shows the last value.
- `paperplane.db` exists in the data folder, with `-wal` and `-shm` files beside it while running.

### 4. Layering
- `cargo tree -p paperplane-ui` shows no diesel.
- `cargo tree -p paperplane-core` shows no gpui and no diesel.

### 5. Isolation
- `PAPERPLANE_HOME=/tmp/pp cargo run -p paperplane` starts a counter at 0 in that folder.

### 6. Hand-off
- Update the root README with the commands and the first-build time.
- Ask the user to review, and commit only after they approve.
