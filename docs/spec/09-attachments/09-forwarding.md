# Step 09 — Forwarding

## What
- Carrying a message's files along when it is forwarded.

## Why
- Module 08 forwards the text only, so a forwarded invoice arrives without the invoice.

## What we want
- A forward opens at once, and its files appear without the user doing anything.
- The user can remove any of them before sending.

## Algorithm

### 1. What is carried
- A forward carries every file of the message it forwards, except inline parts.
- Reply and reply all carry none, as in Gmail and Apple Mail.
- Only the forwarded message's files are carried, not those of the rest of the thread.

### 2. Preparing
- `ComposeService::reply` stays as it is, and still returns a draft that is not stored.
- Have it also return the forwarded message's list of files, which it reads from the stored body.
- The body is downloaded first when it is not stored, which module 08 already does for the quote.

### 3. Copying
- Add `ComposeService::attach_from_message(draft, account, message, positions) -> CoreTask<Vec<DraftAttachment>>`.
- It calls `MailProvider::fetch_attachments` once, and stores each file as `attach_bytes` does.
- Keep the names, types and order the original has.
- Apply the limit from step 02, and fail without storing any file when the set is too large.

### 4. Window
- Open the forward at once with a dimmed chip per file, as step 05 shows a file still being read.
- Save the draft to give it an id, then call `attach_from_message`.
- Swap the dimmed chips for real ones when it answers.
- Keep Send disabled until then, since the message would go out without its files.
- Add the copied files to the window's `opened` draft too, so they do not count as writing.
- Closing that untouched forward deletes its draft, and the files with it.

### 5. Failure
- If the files cannot be fetched, remove the dimmed chips and say why in the error bar, with Retry.
- The user may send the forward without them once the error is dismissed.
- If the original is too large to carry, say so and name the limit.

### 6. Switching sender
- The files are already copied into the draft, so changing From keeps them.

### 7. Reopened drafts
- A forward saved as a draft keeps its copied files like any other draft.
- Nothing is fetched again when it is reopened.
