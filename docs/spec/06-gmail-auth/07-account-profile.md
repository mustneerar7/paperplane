# Step 07 — Account profile and record

## What
- Finding out who signed in, and building the `NewAccount` to store.

## Why
- The UI shows the email and name, and a repeat sign-in must update the same account.

## What we want
- A `NewAccount` with provider `Gmail`, the verified email, the display name and the granted scopes.

## Algorithm

### 1. Identity
- Call `GET https://openidconnect.googleapis.com/v1/userinfo` with the new access token.
- Read `email`, `email_verified` and `name` from the reply.
- Refuse the account if `email_verified` is false.

### 2. Mailbox check
- Call `GET https://gmail.googleapis.com/gmail/v1/users/me/profile`.
- Confirm that its `emailAddress` matches the identity email.
- Keep its `historyId`, because M2 starts its first sync from it.

### 3. Build the record
- `NewAccount` holds the provider, email, name, scopes and `Active` status.

### 4. Mismatch
- If the two emails differ, fail with a clear error, since it means a delegated or odd account.
