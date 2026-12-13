# Step 04 — Toolchain and formatting

## What
- Pin the Rust version and the formatting rules.

## Why
- GPUI tracks the latest stable Rust, so everyone and CI must build with the same version.

## What we want
- Local Homebrew Rust and CI build with the same toolchain, and formatting never causes diff noise.

## Algorithm

### 1. Pin the toolchain
- Add `rust-toolchain.toml` with `channel = "1.100"` and the `rustfmt` and `clippy` components.
- Note in the file that Homebrew Rust ignores it, and only rustup users and CI read it.
- Raise the pin and `rust-version` together whenever GPUI needs a newer compiler.

### 2. Formatting rules
- Add `rustfmt.toml` with `edition = "2024"` and `style_edition = "2024"`.
- Leave every other rustfmt option at its default.

### 3. Editor settings
- Add `.editorconfig` with LF line endings, a final newline and 4-space indents for Rust.

### 4. Check
- Run `cargo fmt --all --check` and expect no changes.
