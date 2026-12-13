# Step 06 — Keychain storage

## What
- `KeychainSecretStore`, the implementation of core's `SecretStore` on the macOS Keychain.

## Why
- Refresh tokens are as sensitive as passwords, and the Keychain encrypts them per user.
- Keeping them out of SQLite means a copied database file leaks no credentials.

## What we want
- `put`, `get` and `delete` work by account id, and nothing secret touches disk outside the Keychain.

## Algorithm

### 1. Entry naming
- Use service `dev.paperplane.Paperplane`.
- Use user `account:<id>:refresh`.

### 2. put
- Call `Entry::new(service, user)?.set_password(token)`.

### 3. get
- Call `get_password`, and map `NoEntry` to `Ok(None)`.

### 4. delete
- Call `delete_credential`, and treat `NoEntry` as success.

### 5. Blocking
- Keychain calls can block on a system prompt, so core always calls them inside `spawn_blocking`.

### 6. Test double
- Provide `InMemorySecretStore` in core's `test-support` feature.
- Tests never touch the real Keychain.

### 7. Check the API first
- `keyring 4` moved its core into `keyring-core`.
- Confirm the `v1` names above on docs.rs before writing this file.
