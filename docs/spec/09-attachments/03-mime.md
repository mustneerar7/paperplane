# Step 03 — MIME with attachments

## What
- Building an outgoing message that carries the draft's files.

## Why
- Core builds the MIME message, so a file must become a part there and not in the provider.
- A wrong structure shows the files inline, or not at all, in some mail clients.

## What we want
- Every major client lists each file once, under the name the user picked.
- A message without files is built byte for byte as before.

## Algorithm

### 1. Structure
- With no files, keep today's `multipart/alternative` as the whole body.
- With files, make the body `multipart/mixed`, with the `multipart/alternative` first and one part per file after it.
- Keep the files in the order the draft has them.

### 2. File parts
- Change `mime::build` to take the files as `&[(DraftAttachment, Vec<u8>)]`, next to the draft.
- Build each part with `MimePart::new(mime_type, bytes).attachment(name)`.
- `mail-builder` picks base64, or a lighter encoding for text files, and either way the bytes arrive unchanged.
- It also writes `Content-Disposition: attachment` with the file name.
- Add no Content-ID, since nothing in the body refers to a file.

### 3. Names
- Send the name as picked, and let `mail-builder` encode non-ASCII names.
- Strip line breaks and other control characters from the name first, so it cannot add a header.
- Replace `/` and `\` with `_`, so no receiver reads the name as a path.
- Use `attachment` when a name is empty after that.

### 4. Types
- Use the type stored with the file in step 02.
- Fall back to `application/octet-stream` for a type that is not two plain tokens, since `mail-builder` writes it unchecked.
- Do the same for `message/*` and `multipart/*`, such as a saved `.eml`, since RFC 2046 forbids base64 for them.
- Send text files as attachments too, and never merge them into the body.

### 5. Send
- In `ComposeService::send`, read the files with `draft_attachment_contents` in the same blocking call as the draft.
- Run `mime::build` in that call too, since encoding 25 MB takes long enough to stall a runtime thread.
- Pass the raw bytes to `MailProvider::send_message` unchanged, whose signature stays as it is.
- Log the number of files and the raw size with the existing "sent a message" line, and no names.
- Fail with `CoreError::AttachmentMissing` before anything is sent if a file's copy is gone.
- Deleting the draft after the send deletes its files too.

### 6. Memory
- A 25 MB send holds the files and the built message at once, about 60 MB for a moment.
- Drop the files as soon as the message is built, before the upload starts.
