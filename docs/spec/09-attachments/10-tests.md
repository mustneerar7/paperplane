# Step 10 — Tests

## What
- Tests for the attachment model, the outgoing message, the upload, received files and both windows.

## Why
- A missing or damaged file is only noticed by the receiver, after it is too late.
- Opening and saving write files from strangers to the user's disk.

## What we want
- Every rule in this module has a deterministic test with no network.

## Algorithm

### 1. Model and storage
- A draft's files round-trip through the db crate with their order, names, types and bytes.
- Saving a draft again keeps its files, and deleting the draft or its account removes them.
- `list_drafts` returns the files' details without loading their content.
- Opening the database deletes copies without a row, and keeps the others.
- A missing copy fails with `AttachmentMissing`, and the file can still be taken off the draft.
- A body stored without a list reads back as `None`, and one stored with an empty list as `Some`.

### 2. Attaching
- A file over the limit is refused, and so is one that takes the total over it.
- A folder and a missing path fail with `FileUnreadable`, and store nothing.
- Known extensions get their type, and unknown ones get `application/octet-stream`.
- The files of a forwarded message are added together, or none of them when one fails.

### 3. MIME
- A draft with two files builds `multipart/mixed` with the alternative first, read back by `mail-parser`.
- Each file reads back with the same bytes, name and type, including an empty file.
- A name with non-ASCII letters, quotes and spaces reads back unchanged.
- A line break in a name cannot add a header, and a `/` cannot make a path.
- A draft without files builds the same structure as before this module.

### 4. Gmail
- A raw message of 1 MB or less still posts base64url JSON, as module 08's tests expect.
- A larger one posts `multipart/related` to the upload path of a `wiremock` server.
- Its JSON part has the `threadId`, and its second part is the raw bytes unchanged.
- A 429 followed by a 200 retries, and a 503 says the send is not confirmed.
- A 404 for the thread sends the message again without it.
- `fetch_attachments` returns the right bytes for each position from a raw fixture, and `None` for a deleted message.

### 5. Received files
- A fixture with a PDF, an inline image and an attached message lists three files with the right flags.
- Names with `../`, leading dots, control characters and 300 letters come out safe.
- A stored body without a list is downloaded once more, and kept as it is when that fails.

### 6. Opening and saving
- A saved file has the downloaded bytes, and never replaces a file already there.
- A name that would leave its folder is refused.
- `pdf` and `png` may open, while `html`, `svg`, `command`, `app` and a name with no extension may not.
- A failed download leaves no partial file.
- When one of several files cannot be saved, the ones already saved are removed.

### 7. Windows
- Using `TestAppContext`, dropping two paths on the compose window shows two chips and stores two files.
- Removing a chip deletes its file, and a message with only a file asks before closing.
- Send stays disabled while a file is being read, and the fake provider gets a message with the files.
- A forward of a message with files opens with their chips, and can be sent after one is removed.
- The thread window shows a chip per file, and a failed open offers Retry.
- Retrying a failed save uses the place the user already picked, and only one save panel opens at a time.
- Tab and shift-tab go round the messages with files, and an error shows on the message it belongs to.
- Closing the thread window stops its download, while a reload leaves it alone.
- A chip removed while a forward's files download leaves that file out.
- A forward whose files fail while it is saved stays open and says so once.
- Closing an untouched forward deletes its draft without waiting for the download.

### 8. The whole trip
- One test sends files from the disk through the real database and the real upload to a `wiremock` server.
- The uploaded message is served back as a received one, and its files are listed, saved and forwarded.
- Every name, type and byte is the same at each stop, for a non-ASCII name, an empty file and a file over 1 MB.

### 9. Manual check
- Send a PDF, a photo and a file with a non-ASCII name to Gmail, Outlook web and Apple Mail.
- Send one message with 24 MB of files, and a reply with a 5 MB file, which must stay in its thread.
- Open and save files received from each of those clients.
- Use only made-up names and content in fixtures.
