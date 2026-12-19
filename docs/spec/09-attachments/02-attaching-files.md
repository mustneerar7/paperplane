# Step 02 — Attaching files

## What
- The service calls that put a file on a draft and take it off again.

## Why
- Reading a file can take a while and can fail, so it belongs in core, off the UI thread.
- Core must refuse what cannot be sent before the user has written the rest of the message.

## What we want
- A picked file is on the draft within a moment, with its name, type and size.
- A file that cannot be sent is refused when it is picked, with a reason the user can act on.

## Algorithm

### 1. Service
- Add `ComposeService::attach(draft: DraftId, path: PathBuf) -> CoreTask<DraftAttachment>`.
- Add `ComposeService::attach_bytes(draft, file: Attachment, content: Vec<u8>)` for step 09, which has no path.
- Add `ComposeService::detach(id: DraftAttachmentId) -> CoreTask<()>`.
- Run all three with `spawn_blocking`, and emit `DraftsChanged` once the write succeeds.
- A draft needs its id first, so the window saves it before the first file, as it does before sending.

### 2. Reading the file
- Read the file's metadata first, and refuse anything but a regular file before reading any bytes.
- That leaves out folders, packages, and pipes that could block the read for good.
- Refuse a file whose size alone is over the limit, so 2 GB of video is never loaded.
- Read the whole file into memory, since the limit keeps it small.
- Take the name from the path's last component, as the user sees it in Finder.
- Empty files are allowed.
- The same file may be attached twice, since two files can share a name.

### 3. Type
- Add `mime_guess 2.0` to the workspace, and guess the type from the file's extension.
- Use `application/octet-stream` when the extension is unknown or missing.
- Do not sniff the content, since a wrong type only changes the icon a receiver sees.

### 4. Limit
- Add `MAX_ATTACHMENTS_SIZE` to core as 25 MB, the sum of every file's size before encoding.
- Gmail's own limit for personal accounts is 25 MB, and base64 makes that about 34 MB on the wire.
- The upload endpoint in step 04 takes 36,700,160 bytes, so 25 MB of files fits with room for the text.
- `attach` fails when the new file would take the draft over the limit, and stores nothing.
- Attach one file at a time, so files dropped together cannot pass the limit between them.
- A Workspace admin may set a lower limit, which Gmail then enforces at send time as `CoreError::Refused`.

### 5. Errors
- Add `CoreError::FileUnreadable(String)` for a file that is missing, a folder, or not readable.
- Add `CoreError::TooLarge` for the limit, with a user message that names 25 MB.
- Log the path at the place of failure, and keep it out of the error's text.

### 6. Send gate
- Add `SendCheck::TooLarge`, which `Draft::send_check` returns when the files' sizes pass the limit.
- `attach` already prevents it, so the check only guards drafts stored by an older limit.
- The window also holds Send back while a file is still being read, as step 05 says.

### 7. Not here
- Building the message from the files is step 03.
- The button, the drop target and the chips are step 05.
