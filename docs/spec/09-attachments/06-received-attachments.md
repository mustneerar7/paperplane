# Step 06 — Received attachments

## What
- Listing the files of a received message when its body is read, and storing that list.

## Why
- The body download already contains every file, so the list costs no extra request.
- A stored list lets the thread window show the files at once, and offline.

## What we want
- A message shows its files as soon as it shows its text.
- Mail stored before this module gets its list the next time it is opened.

## Algorithm

### 1. Reading the parts
- In `gmail/src/body.rs`, walk `message.attachments()` after the text and HTML are taken.
- Give each part its index in that list as `position`.
- Take the name from `attachment_name()`, the type from the part's Content-Type and the size from its decoded content.
- Return the list as `MessageBody::attachments`, which is `Some` even when it is empty.

### 2. Names
- Clean each name with the rule from step 03, since it comes from someone else's message.
- Also drop leading dots, so no file is hidden once saved.
- Cut a name to 200 bytes at a character boundary, keeping its extension.
- Call a part without a name `attachment`, with an extension that fits its type where one is known.
- Call an attached message `Forwarded message.eml`.

### 3. Types
- Lowercase the type, and use `application/octet-stream` when the part has none.
- Trust neither the type nor the extension for safety, which step 07 decides by itself.

### 4. Inline parts
- Mark a part `inline` when it has a Content-ID that the HTML refers to as `cid:`.
- List inline parts as well, since the reader draws no images and they could not be seen otherwise.
- Sort them after the other files for display, and keep each `position` as it was.

### 5. Storing
- `set_body` writes the list with the body in one transaction, as step 01 describes.
- Prefetched bodies get their lists the same way, since they use the same call.
- Leave file names out of `messages_fts` for now.

### 6. Mail stored earlier
- A body stored before this module has `attachments_known = 0`, so `get_body` returns `attachments: None`.
- `MailService::body` then downloads that message once more and stores the result.
- If that download fails, return the stored body, so reading still works offline.
- Do this only when a message is opened, never for the whole mailbox at once.

### 7. Not here
- Nothing is saved to disk in this step.
- Downloading one file is step 07, and showing the list is step 08.
