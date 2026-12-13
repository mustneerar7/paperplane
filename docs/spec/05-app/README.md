# Module 05 — App (`paperplane` binary)

## What we are building
- The executable that resolves paths, sets up logging, opens the database, builds core and runs the UI.

## Why
- Only the binary may know about every layer, so wiring lives in one small, readable place.
- Libraries stay reusable and testable because none of them pick concrete adapters.

## What we want
- `cargo run -p paperplane` opens the hello-world counter window.
- The counter value survives quitting and relaunching.
- `main.rs` stays short, and anything longer moves to a module named after its job.

## Module layout inside the crate
- `main.rs` holds the startup sequence and nothing else.
- `paths.rs` holds the data, config and log folders.
- `logging.rs` holds the tracing setup.
- `config.rs` holds the optional local config file, used from M1.

## Steps
- [01 — Binary crate](01-binary-crate.md)
- [02 — Paths and config](02-paths-and-config.md)
- [03 — Logging](03-logging.md)
- [04 — Startup sequence](04-startup-sequence.md)
- [05 — M0 acceptance](05-m0-acceptance.md)
