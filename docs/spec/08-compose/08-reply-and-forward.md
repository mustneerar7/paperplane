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
- Give every message in the thread window Reply, Reply all and Forward buttons.
- Bind Cmd-R, Cmd-Shift-R and Cmd-Shift-F there, and have them answer the newest message.
- In that window Cmd-R replies, and everywhere else it still checks for new mail.
- The Reply button of a row in the thread list answers that thread's newest message.
- If the message cannot be prepared, say why under the thread with a Retry button, or in the main window for the list.

### 2. Preparing the draft
- `ComposeService::reply(thread, message, kind, format_date)` returns a `Draft` that is not stored yet.
- The UI passes `format_date`, since core knows no time zones.
- Download the message body first if it is not stored.
- If the message has no `message_id_header`, fetch the message again before opening the window.
- Store what was fetched, so a second reply needs no request.

### 3. Recipients
- Reply sets To to the original Reply-To, or the original From when there is none, and leaves Cc empty.
- Reply all sets To to the same address plus the original To, and Cc to the original Cc.
- Forward leaves To and Cc empty.
- Remove the From account's own address from To and Cc.
- When replying to a message the user sent, keep the original To instead of addressing the user.
- When that leaves nobody, as for a message to oneself, address the original From.
- Leave out entries that are not addresses, such as `undisclosed-recipients:;`.

### 4. Subject
- Prefix `Re: ` for replies and `Fwd: ` for forwards.
- Do not add a prefix the subject already starts with, ignoring case, and count `FW:` as `Fwd:`.

### 5. Threading
- Set `in_reply_to` to the original Message-ID.
- Set `references` to the original References followed by its Message-ID.
- Set `thread_remote_id` to the thread's remote id, for replies only.
- Leave the thread out when the user switches From to another account, which has no such thread.

### 6. Quote
- Give each `Block` a `role` of `Written`, `Signature` or `Quoted`, in place of the `signature` flag.
- Have `RichDoc::set_signature` go above the first `Quoted` block, also for a signature picked after None.
- Use the default signature for `MessageKind::Reply`.
- Add "On {date}, {name} wrote:" and the original body as `Quote` blocks below the signature.
- Build the quote from the plain-text body, since the editor cannot hold arbitrary HTML.
- For forwards, add a "Forwarded message" header block with From, Date, Subject and To instead.
- Attachments are not forwarded, since M3 has none.
