# Step 08 — Reply and forward

## What
- Opening the composer from a thread with recipients, subject, quote and threading headers filled in.

## Why
- Most mail sent is a reply, and wrong recipients or broken threads are hard to undo.

## What we want
- A reply lands in the same thread for the sender and every recipient.
- Reply all never addresses the user to themselves.

## Algorithm

### 1. Entry points
- Add Reply, Reply all and Forward actions to the thread view.
- Bind them to Cmd-R, Cmd-Shift-R and Cmd-Shift-F.
- Reply to the newest message of the thread unless a message is selected.

### 2. Headers on demand
- If the message has no `message_id_header`, fetch its metadata headers before opening the window.
- Store what was fetched, so a second reply needs no request.

### 3. Recipients
- Reply sets To to the original Reply-To, or the original From when there is none, and leaves Cc empty.
- Reply all sets To to the same address plus the original To, and Cc to the original Cc.
- Forward leaves To and Cc empty.
- Remove the From account's own address from To and Cc.
- When replying to a message the user sent, keep the original To instead of addressing the user.

### 4. Subject
- Prefix `Re: ` for replies and `Fwd: ` for forwards.
- Do not add a prefix the subject already starts with, ignoring case.

### 5. Threading
- Set `in_reply_to` to the original Message-ID.
- Set `references` to the original References followed by its Message-ID.
- Set `thread_remote_id` to the thread's remote id, for replies only.

### 6. Quote
- Give `RichDoc::set_signature` the quote's start, so a signature picked after None goes above the quote.
- Use the default signature for `MessageKind::Reply`.
- Add "On {date}, {name} wrote:" and the original body as `Quote` blocks below the signature.
- Build the quote from the plain-text body, since the editor cannot hold arbitrary HTML.
- For forwards, add a "Forwarded message" header block with From, Date, Subject and To instead.
