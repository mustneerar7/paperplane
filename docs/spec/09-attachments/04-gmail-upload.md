# Step 04 — Gmail upload

## What
- Sending large messages through Gmail's upload endpoint.

## Why
- Today's send wraps the message in base64url inside JSON, which adds a third to an already encoded message.
- Its 30 second timeout cannot fit 34 MB on a home connection.

## What we want
- A message at the size limit uploads on a slow connection without timing out.
- Small messages go out exactly as they do today.
- A large message is never sent twice.

## Algorithm

### 1. Which path
- Keep `POST users/me/messages/send` with JSON for raw messages up to 1 MB.
- Use the upload endpoint for anything larger.
- Decide inside the Gmail crate from the raw size alone, so core and the trait do not change.

### 2. Request
- Call `POST https://gmail.googleapis.com/upload/gmail/v1/users/me/messages/send?uploadType=multipart`.
- Derive that address from `MAILBOX_URL` by putting `/upload` in front of its path, so tests follow the same rule.
- Send `Content-Type: multipart/related` with a random boundary.
- Make the first part `application/json; charset=UTF-8`, holding `{"threadId": …}` for a reply and `{}` otherwise.
- Make the second part `message/rfc822`, holding the raw bytes as they are, not base64url.
- Build the body by hand, since reqwest's multipart support writes `multipart/form-data` only.
- Draw the boundary from 128 random bits once the message exists, so it cannot turn up in there.

### 3. Timeout
- Allow 30 seconds plus one second for every 100 KB of the message.
- That gives the largest message about six and a half minutes, enough at 100 KB per second.
- Keep the body in `bytes::Bytes`, so a retry does not copy it.

### 4. Repeating
- Use `Repeat::OnlyIfUntouched`, as the JSON send does.
- So a 429 is tried again with backoff, and a 5xx or a lost connection becomes `CoreError::SendUnconfirmed`.
- Do not use a resumable upload yet, since one request keeps that rule simple.

### 5. Answers
- A missing thread still answers 404, and the reply is then sent again without its `threadId`.
- A refusal such as 413 becomes `CoreError::Refused`, as every other 4xx does already.
- Never read the reply's content, since the message is out even if that fails.

### 6. Threading
- Gmail joins a thread only when `threadId` is given, the reply headers are set and the subject matches.
- Step 08 of module 08 already sets all three, and the upload must not change that.

### 7. Facts checked
- The API's description lists the upload path, `message/*` as the accepted type and 36,700,160 bytes as the most.
- It also lists a resumable path, `/resumable/upload/gmail/v1/users/{userId}/messages/send`, which we leave for later.
- Google's upload guide shows the `multipart/related` body with a JSON part and a `message/rfc822` part.
- Whether `threadId` in that JSON part is honoured is not written there, so step 10 checks it by hand.
