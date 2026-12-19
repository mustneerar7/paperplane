# Step 02 — Errors

## What
- One `CoreError` enum used by every core API.

## Why
- The UI needs one error shape it can show, whatever layer failed.

## What we want
- Every fallible core function returns `Result<T, CoreError>`.
- Adapters turn their own errors into `CoreError` at the boundary.

## Algorithm

### 1. Define the enum with `thiserror`
- `Storage(String)` covers database failures.
- `Secrets(String)` covers Keychain failures.
- `Auth(AuthError)` covers sign-in failures.
- `Network(String)` covers connection or HTTP failures.
- `Refused(String)` covers requests the provider got and did not accept.
- `SendUnconfirmed(String)` covers a message that may or may not have gone out.
- `NotFound(&'static str)` covers missing records.
- `Cancelled` covers work stopped because the app is shutting down.

### 2. Keep library types out
- Carry adapter details as strings, so core never depends on diesel or reqwest.

### 3. Add a result alias
- Add `pub type CoreResult<T> = Result<T, CoreError>`.

### 4. Make errors user-presentable
- Add `CoreError::user_message()` that returns one short sentence a person can read.
- Log the full error with `tracing` wherever it is created.
