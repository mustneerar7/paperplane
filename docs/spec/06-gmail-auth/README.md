# Module 06 — Gmail login (M1)

## What we are building
- "Sign in with Google" that adds a Gmail account to Paperplane.
- Two new crates: `paperplane-gmail` for Google auth and later the API, and `paperplane-secrets` for the Keychain.

## Why
- Gmail is our first provider, and every later feature needs a signed-in account with a working token.
- Google only allows OAuth for Gmail access by third-party apps, so password login is not an option.

## What we want
- The user clicks sign in, the browser opens Google consent, and on return the window shows their email.
- The account survives restarts without signing in again, for as long as the refresh token is valid.
- No token ever lands in SQLite, logs or git.

## Flow at a glance
- The UI asks core to start a Gmail login.
- The gmail crate opens a loopback listener on `127.0.0.1` and builds a PKCE auth URL.
- The UI opens that URL with `cx.open_url`.
- Google redirects to the loopback, and the gmail crate swaps the code for tokens.
- Core saves the account row in SQLite and the refresh token in the Keychain.
- Core emits `AccountsChanged`, and the store and views update.

## Scopes for M1 and M2
- `openid`, `email` and `profile` identify the user.
- `https://www.googleapis.com/auth/gmail.modify` allows reading, changing and sending mail, but not deleting it for good. Google classes it as restricted.
- Accounts signed in with `gmail.readonly` keep syncing, and are asked to sign in again at their first action.

## Steps
- [01 — Google Cloud setup](01-google-cloud-setup.md)
- [02 — New crates and config](02-crates-and-config.md)
- [03 — PKCE and the auth URL](03-pkce-and-auth-url.md)
- [04 — Loopback redirect listener](04-loopback-listener.md)
- [05 — Code exchange](05-code-exchange.md)
- [06 — Keychain storage](06-keychain-storage.md)
- [07 — Account profile and record](07-account-profile.md)
- [08 — Account service in core](08-account-service.md)
- [09 — Access tokens and refresh](09-token-refresh.md)
- [10 — Sign out](10-sign-out.md)
- [11 — Login UI](11-login-ui.md)
- [12 — Tests](12-tests.md)
