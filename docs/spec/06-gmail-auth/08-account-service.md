# Step 08 — Account service in core

## What
- `AccountService` in core, which runs the whole login through the provider and ports.

## Why
- Login touches the provider, the db, the Keychain and the event bus, and only core may coordinate them.

## What we want
- `core.accounts().begin_gmail_login()` returns a URL plus a task that ends in a saved `Account`.

## Algorithm

### 1. Begin
- Look up the Gmail `AuthProvider` in the registry.
- Fail with `ProviderNotConfigured` if there is none.
- Call `provider.begin_login()` to get the URL and a `LoginSession`.
- Return `LoginHandle { url, task }`, where `task` is a `CoreTask` that runs steps 2 to 5.

### 2. Finish
- Await `session.finish()`, which waits for the loopback, then exchanges the code and fetches the profile.

### 3. Save the account
- Upsert the `NewAccount` through `AccountRepository` to get the stored `Account`.

### 4. Save the secret
- Put the refresh token in `SecretStore` under the account id.
- If that fails, delete the account row so no half-created account is left behind.

### 5. Announce
- Emit `AccountsChanged`, and return the `Account`.

### 6. Listing
- `list()` returns every account from the repository, for the store to show.
