# Step 01 — Convert the stub into a workspace

## What
- Replace the single `paperplane` package with a virtual workspace manifest.

## Why
- Each layer needs its own crate, so the root can no longer be a package.

## What we want
- The root `Cargo.toml` has a `[workspace]` table and no `[package]` table.
- Four empty crates compile: core, db, ui and app.

## Algorithm

### 1. Create the folders
- Create `crates/core`, `crates/db`, `crates/ui` and `crates/app`.
- Give each library crate a `src/lib.rs`, and give `app` a `src/main.rs`.

### 2. Move the existing entry point
- Move the root `src/main.rs` into `crates/app/src/main.rs`.
- Delete the now-empty root `src` folder.
- Delete the root `Cargo.lock` so it regenerates for the workspace.

### 3. Write the root manifest
- Set `members = ["crates/*"]` so new crates join automatically.
- Set `resolver = "3"`, because a virtual manifest does not get it from an edition.

### 4. Add shared package metadata
- Put `version`, `edition = "2024"`, `rust-version = "1.100"` and `license` under `[workspace.package]`.
- Make every crate inherit them with `version.workspace = true` and the like.

### 5. Name the packages
- Name the libraries `paperplane-core`, `paperplane-db` and `paperplane-ui`.
- Name the binary package `paperplane` so `cargo run -p paperplane` starts the app.
- Mark every crate `publish = false`.

### 6. Check
- Run `cargo build` at the root and expect four crates to compile.
