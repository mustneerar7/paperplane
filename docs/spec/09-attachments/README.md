# Module 09 — Attachments (M4)

## What we are building
- Attaching files to a message in the compose window, and sending them through Gmail.
- Listing the files a received message carries, and opening or saving them.
- Forwarding a message together with its files.

## Why
- Module 08 left attachments out, so the app can neither send a file nor open one it received.
- Opening a message already downloads its files, and `gmail/src/body.rs` throws them away.

## What we want
- A message with files arrives in Gmail, Outlook and Apple Mail with every file intact and named as picked.
- A draft keeps its files when the app restarts, and when the originals are moved or deleted.
- A received file opens with one click, and nothing that can run code is ever launched.
- Core owns the files and builds the MIME message, so a later provider only uploads bytes.

## Scope limits for M4
- No inline images in the body or in signatures, and no pasting of files or images.
- Folders and packages such as `.app` cannot be attached, since nothing zips them yet.
- No paperclip in the thread list, since sync asks for `format=metadata`, which has no parts.
- No preview or Quick Look, and no search by file name.
- No Google Drive links for files above the limit.
- A reply does not carry the original's files; only a forward does.

## What already exists
- `core/src/mime.rs` builds `multipart/alternative`, and `mail-builder` can already add attachment parts.
- `MailboxClient::send_message` posts base64url JSON with a 30 second timeout, which suits small messages only.
- `MailProvider::fetch_body` downloads the whole message with `format=raw`, files included.
- `mail-parser` lists a message's attachment parts through `Message::attachments`.
- GPUI 0.3 has `prompt_for_paths`, `prompt_for_new_path`, `open_with_system`, `reveal_path` and drops of `ExternalPaths`.
- The app already holds `gmail.modify`, which covers both sending and reading, so no new consent is needed.

## Steps
- [01 — Attachment model and schema](01-attachment-model.md)
- [02 — Attaching files](02-attaching-files.md)
- [03 — MIME with attachments](03-mime.md)
- [04 — Gmail upload](04-gmail-upload.md)
- [05 — Compose window](05-compose-window.md)
- [06 — Received attachments](06-received-attachments.md)
- [07 — Opening and saving](07-open-and-save.md)
- [08 — Thread window](08-thread-window.md)
- [09 — Forwarding](09-forwarding.md)
- [10 — Tests](10-tests.md)

## Delivery order
- First sending: steps 01 to 05.
- Then receiving: steps 06 to 08.
- Then forwarding: step 09, which needs both.
- Step 10's tests are written with the step they cover.

## Open questions
- Does Gmail accept 25 MB of files through the API for a personal account, as its web app does?
- Should every send use the upload endpoint, so that there is one path instead of two?
- Should the size limit come from the provider, since Outlook's will differ?
- Should small inline images, such as signature logos, be hidden from the list of files?
- Should Send ask first when the text says "attached" and the message has no file?
- Is a `has:attachment` query during sync worth it, to show a paperclip in the thread list?
