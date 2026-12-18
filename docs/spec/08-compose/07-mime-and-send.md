# Step 07 — MIME and send

## What
- Building the outgoing message in core and uploading it through the provider.

## Why
- Building MIME in core means a later provider only has to upload bytes.
- A failed send must never lose what the user wrote.

## What we want
- A sent message has correct headers, encodings and threading in every major client.
- Send failures leave the window open with the draft intact and a way to retry.

## Algorithm

### 1. Provider trait
- Add `MailProvider::send_message(account, tokens, raw: Vec<u8>, thread_remote_id: Option<String>)`.
- Return `SentMessage { remote_id, thread_remote_id }`.
- Fail with `AuthError::MissingScope` if the account's consent no longer includes sending.

### 2. Gmail
- Call `POST users/me/messages/send` with `raw` as base64url and `threadId` when replying.
- Reuse the API client's retry with jittered backoff for network errors and 429s.
- Write Bcc into the raw message, since Gmail removes the header before delivery.

### 3. MIME builder
- Add the `mail-builder` crate to the workspace, a sibling of the `mail-parser` crate already used.
- Build `multipart/alternative` with `text/plain` first and `text/html` second, from step 04.
- Mark the plain part `format=flowed`, and keep the spaces at the ends of its lines.
- Set From, To, Cc, Bcc, Subject, Date and a new Message-ID.
- Set In-Reply-To and References from `ReplyContext` when there is one.
- Encode non-ASCII names and subjects per RFC 2047.

### 4. Send flow
- Turn text still typed in To, Cc or Bcc into chips first, so none of it is left out.
- Check the send gate from step 05, then save the draft once more.
- Build the message, then call `send_message` on core's runtime.
- On success, delete the draft, update `contacts` for every recipient, and close the window.
- Leave the sent message for the next incremental sync to bring into the database.
- On failure, keep the window open and show an error bar with a Retry button.
