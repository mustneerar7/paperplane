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
- Add `Signature { id, account, name, body: RichDoc, default_new, default_reply }` and a `signature` field on `Draft`.

### 1. Settings page
- Add a Signatures page to Settings, listing signatures grouped by account.
- Edit each signature's name and body with the rich editor from step 03.
- Per account, let "New messages" and "Replies and forwards" each pick a signature or None.

### 2. Import from Gmail
- Offer "Import from Gmail" on each account, reading the signature from `users.settings.sendAs.list`.
- Check that `gmail.modify` allows that call before building it, and record the result in `decisions.md`.
- Convert the signature's HTML into a `RichDoc` through `ui/src/html`, keeping only formats step 03 supports.
- Replace images with their alt text, as the reader already does for remote images.

### 3. Insertion
- For a new message, insert an empty paragraph for the caret, then the account's "New messages" signature.
- For a reply or forward, insert the caret paragraph, then the "Replies and forwards" signature, then the quote.
- Tag the signature's blocks, so the composer can find and replace them later.

### 4. Switching
- A signature dropdown at the right of the format bar switches the signature or picks None.
- Changing From swaps the signature for the new account's default.
- Keep the current signature when switching if the user edited it in this message.
