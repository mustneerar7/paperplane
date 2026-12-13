# Step 02 — New crates and config

## What
- `crates/gmail` (`paperplane-gmail`) and `crates/secrets` (`paperplane-secrets`).
- Loading the Google client config.

## Why
- Provider code and OS secret storage are adapters, so they stay outside core like the db does.

## What we want
- Both crates depend only on core, and `app` wires them in.

## Algorithm

### 1. Workspace dependencies
- Add `oauth2 = "5.0.0"` with default features off and `reqwest` on.
- Add `reqwest = "0.12"` with `rustls` and `json`, matching what `oauth2 5.0` uses.
- Add `keyring = "4.2"` with its default `v1` feature, which uses the macOS Keychain store.
- Add `serde` with `derive`, plus `serde_json`, `toml` and `url`.

### 2. paperplane-gmail
- Depend on core, `oauth2`, `reqwest`, `serde`, `serde_json`, `url`, `tokio` and `tracing`.
- Create `config.rs`, `auth.rs`, `loopback.rs`, `profile.rs` and later `api/`.

### 3. paperplane-secrets
- Depend on core, `keyring` and `tracing`.
- Create one file, `keychain.rs`, that implements `SecretStore`.

### 4. Client config
- `GoogleClientConfig` holds `client_id` and `client_secret`, loaded from `google-client.toml`.
- The app passes it to `GoogleAuth::new(config, http_client)`.
- With no config, `app` registers no Gmail provider, and the UI shows a setup hint instead of the button.

### 5. HTTP client
- Build one `reqwest::Client` in `app`, and share it with the gmail crate.
- Turn redirects off on the client used for token calls, as the oauth2 docs advise.
