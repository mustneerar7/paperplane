# Paperplane

Minimal Rust desktop mail client. Made with intention and detail.
It is a Cargo workspace of layered crates (core, db, ui, app), with Gmail as the first provider.

## Requirements

- Rust 1.100 (pinned in `rust-toolchain.toml`).
- Xcode Command Line Tools (macOS).

## Commands

```sh
cargo build                # build every crate
cargo run -p paperplane    # start the app
cargo test --workspace     # run all tests
```

The first build compiles GPUI and takes a while: `cargo build -p paperplane-ui` took
about 1.5 minutes (257 crates) on an Apple M1 with 8 cores. Later builds take seconds.

## Spec

The plan lives in [docs/spec/README.md](docs/spec/README.md).
