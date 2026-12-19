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
- Return nothing, since no caller needs the new ids and an unreadable reply must not look like a failed send.
- Fail with `AuthError::MissingScope` if the account's consent no longer includes sending.
- Fail with `CoreError::Refused` when the provider does not accept the message.
- Fail with `CoreError::SendUnconfirmed` when the message may have gone out anyway.

### 2. Gmail
- Call `POST users/me/messages/send` with `raw` as base64url and `threadId` when replying.
- Repeat by itself only after a rate limit, with the API client's jittered backoff.
- Never repeat after a 5xx or a lost connection, since the message may be out and would arrive twice.
- If the thread no longer exists, send the reply without its `threadId`.
- Write Bcc into the raw message, since Gmail removes the header before delivery.

### 3. MIME builder
- Add the `mail-builder` crate to the workspace, a sibling of the `mail-parser` crate already used.
- Turn its default features off, so the computer's name cannot end up in a Message-ID.
- Build the message in `core/src/mime.rs`, from the draft and the sender's account.
- Build `multipart/alternative` with `text/plain` first and `text/html` second, from step 04.
- Mark the plain part `format=flowed`, and keep the spaces at the ends of its lines.
- Set From, To, Cc, Bcc, Subject, Date and a new Message-ID at the sender's domain.
- Set In-Reply-To and References from `ReplyContext` when there is one.
- Strip anything from those ids that could end the header early, as they come from someone else's message.
- Encode non-ASCII names and subjects per RFC 2047.

### 4. Send flow
- Turn text still typed in To, Cc or Bcc into chips first, so none of it is left out.
- Check the send gate from step 05, and ask first when only the subject is missing.
- Save the draft once more, then send the stored draft by its id with `ComposeService::send`.
- Lock the window while sending, and do not let it close until the answer is there.
- On success, delete the draft, close the window and sync now, which brings in the sent message.
- Add only the Bcc recipients to `contacts`, since sync counts To and Cc once it finds the sent message.
- If the draft cannot be deleted after a message is out, only log it, so nobody sends it twice.
- On failure, keep the window open and show an error bar with a Retry button.
- For `SendUnconfirmed`, tell the user to look in Sent before they retry.

### 5. Window
- Put Send at the right end of the title bar, and bind Cmd-Enter to it.
- Disable Send without recipients or with an invalid address, counting addresses still being typed.
