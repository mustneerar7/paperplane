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
- `ComposeService::reply` returns an `Answer`, with a draft that is still not stored and the `CarriedFiles` to put on it.
- `CarriedFiles` has the account, the message's remote id and the files, and is empty for a reply.
- Read the files from the stored body, or ask for them as step 06 does when it has no list.
- Fail the forward if that list cannot be had, so nobody sends it without knowing about its files.
- The body is downloaded first when it is not stored, which module 08 already does for the quote.

### 3. Copying
- Add `ComposeService::attach_from_message(draft, carried) -> CoreTask<Vec<DraftAttachment>>`.
- It uses the copies opened in step 07 when they are all there, and one `MailProvider::fetch_attachments` otherwise.
- Keep the names, types and order the original has.
- Apply the limit from step 02, before the download when the files alone are over it.
- Add all of the files or none, and take back the ones already added when one fails.

### 4. Window
- Open the forward at once with a dimmed chip per file, as step 05 shows a file still being read.
- Use the queue of step 05, which saves the draft to give it an id, then calls `attach_from_message`.
- Swap the dimmed chips for real ones when it answers.
- Keep Send disabled until then, since the message would go out without its files.
- Add the copied files to the window's `opened` draft too, so they do not count as writing.
- Closing that untouched forward deletes its draft and the files with it, and so does quitting the app.
- Discarding does not wait for the download, since a file that arrives for a deleted draft is dropped.
- Saving does wait for it, and keeps the window open if it fails.
- Taking a chip off during the download leaves that file out.

### 5. Failure
- If the files cannot be fetched, remove the dimmed chips and say why in a bar of its own, with Retry and Dismiss.
- Keep Send disabled while that bar shows, and let the forward go without the files once it is dismissed.
- Leave out Retry when the message is gone, or when its files are over the limit, which the bar names.

### 6. Switching sender
- The files are already copied into the draft, so changing From keeps them.

### 7. Reopened drafts
- A forward saved as a draft keeps its copied files like any other draft.
- Nothing is fetched again when it is reopened.
