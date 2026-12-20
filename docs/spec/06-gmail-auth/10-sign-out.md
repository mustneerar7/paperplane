# Step 10 — Sign out

## What
- Removing an account from Paperplane and revoking its Google grant.

## Why
- Users expect sign-out to cut access at Google too, not just hide the account locally.

## What we want
- After sign-out, the token is revoked, the Keychain entry is gone and the account row is deleted.

## Algorithm

### 1. Revoke
- Fetch the refresh token from `SecretStore`.
- Send a POST to `https://oauth2.googleapis.com/revoke` with `token=<refresh token>`.
- Treat HTTP 400 `invalid_token` as already revoked, which counts as success.

### 2. Clear the secret
- Delete the Keychain entry, even if the revoke failed because we are offline.

### 3. Clear the data
- Delete the account row, and let `ON DELETE CASCADE` remove its mail from M2 on.
- Drop the account's cached access token.
- Delete `paperplane.db.bak`, since the copy from before the last upgrade may hold the account's mail.
- Clear the deleted words from the search index, compact the database file and empty the WAL file.
- A cleanup step that fails is logged and does not fail the sign-out, as the account is already gone.

### 4. Announce
- Emit `AccountsChanged`.

### 5. Offline sign-out
- If the revoke could not reach Google, log a warning and still finish locally.
- Tell the user they can also remove access at myaccount.google.com.
