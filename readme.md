# Paperplane

Minimal Rust desktop mail client. Made with intention and detail.
It is a Cargo workspace of layered crates (core, db, gmail, secrets, ui, app), with Gmail as the first provider.

## Requirements

- Rust 1.100 (pinned in `rust-toolchain.toml`).
- Xcode Command Line Tools (macOS).

## Commands

```sh
cargo build                # build every crate
cargo run -p paperplane    # start the app
cargo test --workspace     # run all tests
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings   # what CI checks
```

The first build compiles GPUI and SQLite and takes a while: a cold `cargo build` took
about 1 minute 45 seconds (334 crates) on an Apple M1 with 8 cores. Later builds take seconds.

## Running

- Data, including `paperplane.db`, lives in `~/Library/Application Support/dev.paperplane.Paperplane`.
- Logs go to the terminal and to `logs/paperplane.log` in that folder.
- `PAPERPLANE_HOME=/tmp/pp cargo run -p paperplane` keeps everything under `/tmp/pp` instead,
  for a throwaway run that starts from scratch.
- `RUST_LOG=debug cargo run -p paperplane` shows more; the default is `info` for Paperplane
  and `warn` for everything else.
- When launched from a terminal, the window may open behind it: click Paperplane in the Dock.

## Spec

The plan lives in [docs/spec/README.md](docs/spec/README.md).
