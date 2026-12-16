# Step 07 — Message content

## What
- Fetching and parsing full message bodies when needed.

## Why
- Bodies are most of a mailbox's size, so fetching them lazily keeps the first sync fast.

## What we want
- Opening a message shows its text within a second, and stays instant after that.

## Algorithm

### 1. Lazy fetch
- When a thread opens, fetch bodies for messages with `has_body = 0`.
- Call `messages.get?format=raw` for each.

### 2. Decode
- Decode the base64url `raw` field into RFC 822 bytes.

### 3. Parse
- Parse the bytes with `mail-parser`.
- Take the first `text/plain` part and the first `text/html` part.

### 4. Store
- Write the text and HTML into `bodies`, and set `has_body = 1`.
- Add the plain text to `messages_fts`.

### 5. Prefetch
- After the initial sync, fetch bodies for the newest 50 inbox messages in the background.

### 6. Safety
- Never run scripts or load remote images from HTML.
- Show HTML by turning the parts we know into GPUI elements, so nothing else in it can act.
- Open only `http`, `https` and `mailto` links, and only on a click.
- Fall back to the plain text when the HTML is empty or too large to draw smoothly.
