# Step 03 — Gmail API client

## What
- A thin, typed client for the handful of Gmail REST endpoints we use.

## Why
- Google's generated crates are large, and we need fewer than ten calls.
- A small client is easier to mock and to throttle.

## What we want
- Typed methods that take an account, add auth, retry politely and return serde structs.

## Algorithm

### 1. Endpoints
- All calls go under `https://gmail.googleapis.com/gmail/v1/users/me/`.
- Use `labels`, `messages`, `messages/{id}` and `history`.
- Use `profile`, which step 07 of module 06 already calls.

### 2. Auth
- Get the token from `TokenManager::access_token` before each call.
- On a 401, refresh once and retry once.

### 3. Rate limits
- On 429, or on 403 with `rateLimitExceeded` or `userRateLimitExceeded`, back off and retry.
- Back off exponentially from 1 second up to 32 seconds, with random jitter.
- Allow at most 10 requests in flight per account.

### 4. Paging
- Follow `nextPageToken` until it is missing or our limit is reached.

### 5. Batching
- Fetch message metadata with up to 10 concurrent single requests at first.
- Move to the `/batch/gmail/v1` endpoint later, only if profiling shows the need.

### 6. Types
- Define serde structs for only the fields we read, and ignore unknown fields.
