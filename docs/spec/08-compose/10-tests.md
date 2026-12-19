# Step 10 — Tests

## What
- Tests for the composer's model, output, sending and window.

## Why
- A wrong recipient or a broken message cannot be taken back once sent.

## What we want
- Every rule in this module has a deterministic test with no network.

## Algorithm

### 1. RichDoc
- Toggling a mark across several runs adds it where missing and removes it when all have it.
- Splitting and merging blocks keeps marks and links on the right text.
- Tab and Shift-Tab keep list depth between 0 and 3.
- Undo groups typing bursts and keeps each format change separate.

### 2. Output
- Golden files hold the HTML and plain text for each format, nested lists and a signature.
- Two more pairs hold a reply and a forward, with the signature above the original.
- They are in `crates/core/tests/fixtures/`, and are only changed by hand after reading the difference.
- Link targets other than `http`, `https` and `mailto` come out as plain text.

### 3. MIME
- Non-ASCII names and subjects are encoded per RFC 2047 and read back by `mail-parser` unchanged.
- Replies carry In-Reply-To and References built from the original.

### 4. Recipients
- Each reply, reply-all and forward rule from step 08 has its own test.
- Replying to the user's own message keeps the original To.
- Duplicate addresses across To, Cc and Bcc are dropped.

### 5. Gmail
- `send_message` posts base64url `raw` and `threadId` to a `wiremock` server, as the existing API tests do.
- A 429 followed by a 200 retries and succeeds.
- A 503 or a lost connection is not repeated, and says the send is not confirmed.

### 6. Window
- Using `TestAppContext`, as `compose_opens_a_new_window` does, Cmd-Shift-C shows the Cc row.
- Typing an address and a comma makes a chip, and an invalid address disables Send.
- Cmd-Enter with a valid draft calls the fake provider once and closes the window.
- A failed send keeps the message and its draft, and Retry sends it.
- While a message is being sent, typing changes nothing and the window does not close.
- A pause in the writing saves one draft, and each way to close the window keeps or deletes it.
- A saved draft opens with its recipients and signature, and is saved in its place.

### 7. Manual check
- Send one message with every format to Gmail, Outlook web and Apple Mail, and compare each with the composer.
- Include both headings, all four marks, a link, a nested list, a quote and a signature.
- Reply from each of them, answer that reply from paperplane, and check that it stays one thread on both sides.
- Use only made-up addresses and content in fixtures and golden files.
