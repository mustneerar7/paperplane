# Step 05 — Repository hygiene

## What
- Ignore rules, a short root README and the first commit.

## Why
- A mail client handles credentials, so secrets must never reach git, even by accident.

## What we want
- Git sees only source files, and a fresh clone builds with one command.

## Algorithm

### 1. Ignore rules
- Ignore `/target`.
- Ignore `*.db`, `*.db-wal` and `*.db-shm` so local databases never get committed.
- Ignore `.env`, `google-client.toml` and every `*.secret.*` file.
- Ignore `.DS_Store`.

### 2. Root README
- Say in a few lines what Paperplane is.
- List the build requirements: Rust 1.100 and Xcode Command Line Tools.
- Give the commands for building, running and testing.
- Link to `docs/spec/README.md`.

### 3. Cargo.lock
- Commit `Cargo.lock`, because this workspace builds an application.

### 4. First commit
- Make the first commit only after the M0 scaffold builds and the user approves.
- Commit to a feature branch rather than `master`.
