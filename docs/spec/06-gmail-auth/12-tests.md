# Step 12 — Tests

## What
- Tests for every login stage, with no real Google traffic in CI.

## Why
- Auth bugs lock users out or leak tokens, so each stage needs its own check.

## What we want
- `cargo test --workspace` covers login without network, and one ignored test runs the real flow by hand.

## Algorithm

### 1. Gmail crate unit tests
- The auth URL holds every scope, the PKCE challenge, the state, `access_type` and the redirect port.
- The loopback listener returns the code for a matching state.
- The listener rejects a wrong state and returns `Denied` on `error=access_denied`.
- The listener ignores `/favicon.ico` and keeps waiting.

### 2. Mock token server
- Point the token and userinfo URLs at a local mock using `wiremock` as a dev-dependency.
- A missing refresh token gives `NoRefreshToken`.
- `invalid_grant` gives `Expired`.

### 3. Core account service tests
- With a fake provider, login saves the row and the secret and emits `AccountsChanged`.
- A secret-store failure rolls back the account row.
- An expired refresh token sets `NeedsReauth`.

### 4. UI store tests
- The login states move from `Idle` to `WaitingForBrowser`, then back to `Idle` with one account.
- Cancel returns to `Idle` and leaves no account behind.
- Each link at the bottom of the welcome page opens its own address.

### 5. Manual end-to-end
- An `#[ignore]` test runs a real sign-in with a test user and prints only the email.
