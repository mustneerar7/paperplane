# Module 08 — Compose and send (M3)

## What we are building
- A compose window that writes, formats and sends mail through Gmail.
- Formatted bodies with headings, Cc and Bcc recipients, and a signature per sender.
- Reply, reply all and forward from a thread.

## Why
- Before this module Cmd-N opened an empty window, so the app could read mail but not answer it.
- Sending is the first item on the launch list in `todo.md`.

## What we want
- A formatted message with Cc and Bcc arrives in Gmail, Outlook and Apple Mail looking as written.
- The sender's default signature appears on open and follows the From account.
- A reply lands in the same thread for the sender and every recipient.
- Core owns drafts and builds the MIME message, so a later provider only uploads bytes.

## Scope limits for M3
- No attachments or inline images, including images in signatures.
- Drafts are saved locally only and are not synced to Gmail's Drafts folder.
- No scheduled send, undo send, templates or spell check.
- Paste is plain text only.

## What already exists
- `ComposeView` in `crates/ui/src/views/compose/` first opened a 720×560 placeholder window.
- Cmd-N, the sidebar Compose button, the New Message menu item and the mail page all open it.
- The app already asks for `gmail.modify`, which allows `messages.send`, so no new consent is needed.
- `ui/src/html` can read HTML mail, which imported signatures and quoted text reuse.

## Steps
- [01 — Text input](01-text-input.md)
- [02 — Compose model and schema](02-compose-model.md)
- [03 — Rich text editor](03-rich-text-editor.md)
- [04 — HTML and plain-text output](04-output.md)
- [05 — Recipients](05-recipients.md)
- [06 — Signatures](06-signatures.md)
- [07 — MIME and send](07-mime-and-send.md)
- [08 — Reply and forward](08-reply-and-forward.md)
- [09 — Compose window](09-compose-window.md)
- [10 — Tests](10-tests.md)

## Delivery order
- First plain send: steps 01, 02, 05, 07 and 09 with a plain body.
- Then rich text: steps 03 and 04.
- Then signatures: step 06.
- Then replies and autocomplete: step 08 and the rest of step 05.

## Open questions
- Should drafts also sync to Gmail's Drafts folder, so they show on the phone?
- Should From also list Gmail send-as aliases, not only signed-in accounts?
- Does GPUI 0.3's macOS clipboard expose HTML, so rich paste can come later?
- Is a short undo-send delay, such as 5 seconds, wanted with the first send?
