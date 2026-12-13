# Step 10 — Tests

## What
- Tests for sync logic against recorded Gmail responses.

## Why
- Sync bugs silently lose or duplicate mail, which users never forgive.

## What we want
- Each sync path has a deterministic test with no network.

## Algorithm

### 1. Fixtures
- Store trimmed JSON responses for labels, messages, history and profile under `crates/gmail/tests/fixtures`.
- Use only made-up addresses and content in the fixtures.

### 2. Mock server
- Serve the fixtures with `wiremock`, and point the API client's base URL at it.

### 3. Initial sync
- A fresh sync stores the expected thread and message counts and the cursor.
- Killing the sync mid-way and running it again gives no duplicates.

### 4. Incremental sync
- Add, delete and relabel fixtures each produce the right local change.
- A history 404 triggers a full resync and removes stale messages.

### 5. Rate limiting
- A 429 followed by a 200 retries and succeeds.
- Repeated 429s end with a recorded error, not a hang.

### 6. Repository
- Thread roll-up stays correct after messages are added and removed.
- Listing 100 threads from a 50,000-message seeded database stays within the target time.
