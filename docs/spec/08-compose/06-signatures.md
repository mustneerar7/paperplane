# Step 06 — Signatures

## What
- Rich signatures per account, managed in Settings and added to messages automatically.

## Why
- People sign most work mail, and typing a signature by hand each time is slow and inconsistent.
- Each account usually needs its own signature, such as work and personal.

## What we want
- The right signature appears when the composer opens, with no clicks.
- Changing the From account changes the signature to match.

## Algorithm

### 0. Storage
- Add a migration with `signatures`: `id`, `account_id`, `name`, `body_json`, `default_new`, `default_reply` and `updated_at`.
- Let the database allow at most one default per account and kind of message.
- Make an account's first signature its default for new messages, replies and forwards.
- Add `Signature { id, account, name, body: RichDoc, default_new, default_reply }` and a `signature` field on `Draft`.
- Keep a draft when its signature is deleted, and count a draft holding only a signature as empty.

### 1. Settings window
- Open Settings with Cmd-comma, the app menu or the composer's signature menu, in one window at most.
- List signatures grouped by account, and edit the selected one's name and body with the editor from step 03.
- Save each change as it is made, one save at a time per signature, so an older text never lands last.
- Per account, let "New messages" and "Replies and forwards" each pick a signature or None.

### 2. Import from Gmail
- Offer "Import from Gmail" on each account, reading `users.settings.sendAs.list`.
- Take the signature of the account's own address, or else the first of its other addresses that has one.
- Add it as a new signature named "Gmail", and never change one the user already has.
- Convert the HTML into a `RichDoc` in `ui/src/html/rich.rs`, keeping only formats step 03 supports.
- Turn large bold text into a heading, and each table row into a line, or into several when a cell has several.
- Replace images with their alt text, as the reader already does for remote images.
- Say so under the account when Gmail has no signature with text.

### 3. Insertion
- For a new message, insert an empty paragraph for the caret, then the account's "New messages" signature.
- For a reply or forward, insert the caret paragraph, then the "Replies and forwards" signature, then the quote.
- Tag the signature's blocks, so the composer can find and replace them later.
- Leave 12px above the signature, in the editor and in the sent HTML.
- A click on the empty space below the text goes to the end of the message, not of the signature.
- Enter at the very start of the signature adds a line to the message.

### 4. Switching
- A signature dropdown at the right, above the body, switches the signature or picks None, and can be undone.
- Changing From swaps the signature for the new account's default.
- Keep the current signature when switching if the user edited or deleted it in this message.
- A signature changed in Settings does not change messages that are already open.
