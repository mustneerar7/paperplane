# Step 05 — Code exchange

## What
- Swapping the authorisation code for an access token and a refresh token.

## Why
- The refresh token is the long-lived credential, and the access token is what API calls use.

## What we want
- A `TokenSet` holding the access token, its expiry, the refresh token and the granted scopes.

## Algorithm

### 1. Exchange
- Call `exchange_code(code)` with `set_pkce_verifier(verifier)`.
- Send it through the shared HTTP client, which has redirects off.

### 2. Validate
- Fail with `AuthError::NoRefreshToken` if no refresh token came back.
- Read the granted scopes from the response, not from what we asked for.
- Fail with `AuthError::MissingScope` if neither `gmail.modify` nor `gmail.readonly` was granted, since users can untick it.

### 3. Expiry
- Compute `expires_at` as now plus `expires_in`, minus a 60-second safety margin.

### 4. Errors
- Map `invalid_grant` to `AuthError::Expired`.
- Map network failures to `CoreError::Network`.
- Log the error code from the response, never the request body.

### 5. Hand back
- Return `LoginOutcome` with the token set, ready for the profile step.
