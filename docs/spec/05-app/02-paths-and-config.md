# Step 02 — Paths and config

## What
- `AppPaths`, which finds the platform folders for data, config and logs.

## Why
- On macOS, data belongs in `~/Library/Application Support`, not in the working folder.
- Tests and developers need to point the app at a throwaway folder.

## What we want
- The database lives at `<data_dir>/paperplane.db`.
- Setting `PAPERPLANE_HOME` moves every folder under one root.

## Algorithm

### 1. Resolve
- If `PAPERPLANE_HOME` is set, use `<home>/data`, `<home>/config` and `<home>/logs`.
- Otherwise use `ProjectDirs::from("dev", "paperplane", "Paperplane")` from the `directories` crate.
- Take `data_dir()`, `config_dir()` and a `logs` folder under the data folder.

### 2. Create
- Create every folder with `create_dir_all` before anything else runs.

### 3. Identifier
- Treat `dev.paperplane.Paperplane` as the bundle identifier for future packaging, and never change it.

### 4. Config file (M1)
- Read `<config_dir>/google-client.toml` when it exists.
- It holds the Google OAuth `client_id` and `client_secret`.
- A missing file is not an error in M0, and the login button just explains what to set up.
