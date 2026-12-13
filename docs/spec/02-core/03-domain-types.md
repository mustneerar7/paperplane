# Step 03 — Domain types

## What
- Plain Rust types for the things the app talks about.

## Why
- The UI and db speak these types, so neither one leaks its internals to the other.

## What we want
- Types that are small, `Clone` and `Debug`, with no framework derives.

## Algorithm

### 1. M0 types
- `SettingKey` is an enum of known keys, with `Counter` first.
- `SettingKey::as_str()` gives the stable string stored in the database.

### 2. M1 types, added when M1 starts
- `AccountId` is a newtype over `i64`.
- `ProviderKind` is an enum that starts with `Gmail`.
- `AccountStatus` is `Active`, `NeedsReauth` or `Disabled`.
- `Account` holds id, provider, email, display name, granted scopes, status and creation time.
- `NewAccount` is the same without id and time, and it is used for inserts.

### 3. M2 types, added when M2 starts
- `Label`, `ThreadSummary`, `MessageHeader` and `MessageBody` cover mail.
- `SyncState` holds the provider cursor, such as Gmail's `historyId`.

### 4. Time
- Store times as UTC unix milliseconds in an `i64` newtype `Timestamp`.
- Choose a date-time crate only when the UI first needs to format dates.
