# Step 09 — Access tokens and refresh

## What
- `TokenManager` in the gmail crate, which hands out valid access tokens on demand.

## Why
- Access tokens last about an hour, and every API call needs a fresh one.
- A revoked or expired refresh token must flip the account to "needs sign-in" instead of erroring forever.

## What we want
- `access_token(account)` returns a cached token, or quietly refreshes one.

## Algorithm

### 1. Cache
- Hold `Mutex<HashMap<AccountId, (AccessToken, Instant)>>` in memory only.

### 2. Hit
- If a cached token has more than 60 seconds left, return it.

### 3. Refresh
- Fetch the refresh token from `SecretStore`.
- Call `exchange_refresh_token`, then cache and return the new token.
- Allow only one refresh per account at a time, using a per-account async lock.

### 4. Rotation
- If Google returns a new refresh token, overwrite the stored one.

### 5. Failure
- On `invalid_grant`, set the account to `NeedsReauth` through core.
- Emit `AccountStatusChanged`, and return `AuthError::Expired`.
- On a network error, return it unchanged and leave the status alone.

### 6. Re-authorise
- Signing in again for a `NeedsReauth` account reuses the login flow with `login_hint`.
- That sign-in updates the same account row.
