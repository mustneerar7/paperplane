# Step 08 — Provider traits (M1)

## What
- The traits each mail provider implements: `AuthProvider` and `MailProvider`.

## Why
- Gmail is first, but IMAP providers must later fit without core changes.

## What we want
- Gmail implements both traits in its own crate, and core only sees the traits.

## Algorithm

### 1. AuthProvider
- `kind() -> ProviderKind` names the provider.
- `begin_login() -> CoreResult<LoginSession>` returns the URL to open and a pending handle.
- `LoginSession::finish() -> CoreResult<LoginOutcome>` waits for the redirect and exchanges the code.
- `LoginOutcome` carries the email, display name, scopes and refresh token.
- `access_token(account, refresh_token) -> CoreResult<AccessToken>` returns a fresh access token.
- `revoke(refresh_token) -> CoreResult<()>` signs out at the provider.

### 2. MailProvider (M2)
- `list_labels(account) -> CoreResult<Vec<Label>>` lists labels.
- `full_sync(account, sink) -> CoreResult<SyncState>` downloads everything.
- `incremental_sync(account, state, sink) -> CoreResult<SyncOutcome>` applies changes since the cursor.
- `fetch_body(account, message_id) -> CoreResult<MessageBody>` downloads one body.

### 3. Async traits
- Use native `async fn` in traits, with `Send` bounds spelled out where `dyn` is needed.
- If object safety gets in the way, store providers in an enum keyed by `ProviderKind`.

### 4. Registry
- Give `Core` a provider registry that maps `ProviderKind` to its implementation.
