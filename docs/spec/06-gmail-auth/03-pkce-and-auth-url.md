# Step 03 — PKCE and the auth URL

## What
- Building Google's authorisation URL with PKCE and a CSRF state value.

## Why
- PKCE stops anyone who intercepts the auth code from using it.
- The state value stops forged redirects from completing a login.

## What we want
- A URL that opens Google consent for our scopes and redirects to our loopback port.

## Algorithm

### 1. Client
- Build an `oauth2` client with our client id and secret.
- Set the auth URL to `https://accounts.google.com/o/oauth2/v2/auth`.
- Set the token URL to `https://oauth2.googleapis.com/token`.
- Set the redirect URL to `http://127.0.0.1:<port>`, using the port from the loopback step.

### 2. PKCE
- Call `PkceCodeChallenge::new_random_sha256()` to get a challenge and its verifier.
- Keep the verifier in memory for this login only.

### 3. State
- Call `CsrfToken::new_random()`, and keep it to compare against the redirect.

### 4. Extra parameters
- Add `access_type=offline` so Google returns a refresh token.
- Add `prompt=consent` so a repeat sign-in still returns a refresh token.
- Add `login_hint=<email>` when re-authorising a known account.
- Leave out `include_granted_scopes`, which Google does not support for desktop apps.

### 5. Result
- Return the URL, plus a `PendingLogin` holding the verifier, the state and the listener.
