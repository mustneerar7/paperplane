# Step 04 — Loopback redirect listener

## What
- A one-shot local HTTP listener that catches Google's redirect.

## Why
- Google's recommended flow for desktop apps redirects to a loopback address on any free port.
- The system browser keeps the user's Google session and passkeys, unlike an embedded web view.

## What we want
- The listener catches the code and state, shows a friendly page, and then shuts down.

## Algorithm

### 1. Bind
- Bind a `tokio::net::TcpListener` to `127.0.0.1:0`, letting the OS pick a free port.
- Read back the chosen port for the redirect URL.
- Use `127.0.0.1`, not `localhost`, as Google recommends.

### 2. Wait
- Accept connections until a valid redirect arrives, the user cancels, or 5 minutes pass.
- Answer any other path, such as `/favicon.ico`, with 404 and keep waiting.

### 3. Parse
- Read the first request line and take the path and query.
- Parse the query with `url::form_urlencoded`.
- If `error` is present, end with `AuthError::Denied`, which covers the user pressing cancel.

### 4. Check
- Compare `state` with the expected value in constant time.
- On a mismatch, end with `AuthError::StateMismatch` and do not exchange the code.

### 5. Reply
- Keep the tab waiting until the code is exchanged and the account checked, so it never says "signed in" too early.
- Send a small HTML page with the result and "You can close this tab and return to Paperplane".
- If access to Gmail was left out, redirect the tab to a second consent page instead (step 05).
- Drop the listener when the login ends, so the port is released.

### 6. Cancel
- Dropping the `PendingLogin` future stops the wait, so cancelling in the UI is just a drop.
