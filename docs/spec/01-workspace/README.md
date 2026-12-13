# Module 01 — Workspace

## What we are building
- A virtual Cargo workspace with one folder per crate under `crates/`.
- Shared versions, lints, profiles and tooling defined once at the root.

## Why
- One root manifest stops version drift between crates.
- Crate boundaries enforce the layer rules at compile time.

## What we want
- `cargo build`, `cargo test`, `cargo clippy` and `cargo fmt --check` all pass from the root.
- The old single-package stub is gone, and its `main.rs` lives in `crates/app`.

## Target layout
- `Cargo.toml` is the virtual workspace manifest.
- `crates/core` holds `paperplane-core`, with no UI and no SQL.
- `crates/db` holds `paperplane-db`, with Diesel, migrations and repositories.
- `crates/ui` holds `paperplane-ui`, with GPUI views and the global store.
- `crates/app` holds the `paperplane` binary that wires everything.
- `crates/secrets` and `crates/gmail` are added later, in M1.
- `docs/spec` holds this plan.

## Dependency direction
- `core` depends on no other workspace crate.
- `db`, `ui`, `secrets` and `gmail` depend only on `core`.
- `app` depends on every other crate and is the only place they meet.
- `ui` never depends on `db`, and `db` never depends on `ui`.

## Steps
- [01 — Convert the stub into a workspace](01-convert-to-workspace.md)
- [02 — Shared dependencies](02-shared-dependencies.md)
- [03 — Lints and build profiles](03-lints-and-profiles.md)
- [04 — Toolchain and formatting](04-toolchain-and-format.md)
- [05 — Repository hygiene](05-repo-hygiene.md)
- [06 — Continuous integration](06-ci.md)
