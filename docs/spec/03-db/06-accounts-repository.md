# Step 06 — Accounts repository (M1)

## What
- `DieselAccounts`, the implementation of core's `AccountRepository`.

## Why
- Gmail login must remember which accounts exist and whether they need re-authorising.

## What we want
- Accounts persist across restarts, and their tokens stay in the Keychain.

## Algorithm

### 1. insert
- Insert a `NewAccount`, using `RETURNING` to get back the full row.
- Signing in again with the same provider and email updates the existing row instead of failing.

### 2. get and list
- Select by id.
- List all accounts ordered by `created_at`.

### 3. update_status
- Set `status` and `updated_at` for one id.
- Return `NotFound` when no row changed.

### 4. delete
- Delete by id.
- Rely on later mail tables using `ON DELETE CASCADE` so the account's mail goes with it.

### 5. Conversions
- Store `ProviderKind` and `AccountStatus` as lowercase strings.
- Reject unknown strings with an error, and never fall back to a default silently.
