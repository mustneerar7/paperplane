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

### 3. Access to Gmail left out
- Next to the sign-in scopes, Google shows Gmail as a box the user has to tick, and many miss it.
- If neither `gmail.modify` nor `gmail.readonly` was granted, ask again for `gmail.modify` alone, which Google shows without a box.
- Use a new state and PKCE verifier, and `login_hint` with the address that just signed in.
- Read the name and picture with the first access token, and keep the refresh token of the second.
- Fail with `AuthError::MissingScope` if it is left out again.

### 4. Expiry
- Compute `expires_at` as now plus `expires_in`, minus a 60-second safety margin.

### 5. Errors
- Map `invalid_grant` to `AuthError::Expired`.
- Map network failures to `CoreError::Network`.
- Log the error code from the response, never the request body.

### 6. Hand back
- Return `LoginOutcome` with the token set, ready for the profile step.
