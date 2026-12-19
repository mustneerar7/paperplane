# Step 07 — Opening and saving

## What
- Downloading a received file, and opening it or saving it where the user chooses.

## Why
- A file is only useful once another app can read it.
- A received file is untrusted, and opening the wrong kind runs someone else's code.

## What we want
- One click opens a document in its usual app.
- No file from a message is ever run, and none is written outside the folder it was meant for.

## Algorithm

### 1. Provider trait
- Add `MailProvider::fetch_attachments(account, tokens, remote_id, positions: Vec<u32>)`.
- It returns the content of each asked part in the same order, or `None` if the message no longer exists.
- It fails with `CoreError::NotFound("attachment")` when the message has no part at a position.
- One call covers several files, so saving all of them downloads the message once.

### 2. Gmail
- Download the message with `raw_message`, as `fetch_body` does, and parse it with `mail-parser`.
- Take the parts from `message.attachments()` by index, which matches the positions step 06 stored.
- Do not use `messages.attachments.get`, which needs `format=full` first to learn its ids.
- The cost is downloading the whole message for one file, which Gmail caps at tens of megabytes.

### 3. Cache folder
- Add `AppPaths::cache_dir`, under `PAPERPLANE_HOME/cache` in tests and the system's cache folder otherwise.
- Hand its `attachments` folder to core through `CoreBuilder`.
- Write a file opened from a message to `attachments/<message id>/<position>/<name>`.
- Reuse a file already there when its size matches the stored one.
- Empty the folder when the app starts, since everything in it can be downloaded again.

### 4. Service
- Add `MailService::open_attachment(account, message, position) -> CoreTask<PathBuf>`, which fills the cache and returns the path.
- Add `MailService::save_attachments(account, message, positions, folder) -> CoreTask<Vec<PathBuf>>`.
- Add `MailService::save_attachment_as(account, message, position, path) -> CoreTask<()>` for a path the user typed.
- Write to a temporary name beside the target and rename it, so a failed download leaves no half file.
- In a folder, never replace an existing file, and add ` 2`, ` 3` and so on before the extension instead.

### 5. Path safety
- Build every path from the cleaned name of step 06, and check the result is still inside its folder.
- Refuse a name that is empty, `.` or `..` after cleaning.
- Never use a name or a path taken from the message's headers as it is.

### 6. What may open
- Hand a file to `cx.open_with_system` only when its extension is on a short list core keeps.
- The list has documents, images, audio, video, archives and plain text, such as `pdf`, `docx`, `png`, `mp4`, `zip` and `txt`.
- Reveal every other file in Finder with `cx.reveal_path`, and launch nothing.
- Leave `html`, `svg` and every script or app type off the list, since opening them runs code.
- Decide from the cleaned name's last extension, in lowercase, and never from the type the sender claimed.
- Set `LSFileQuarantineEnabled` in the bundle's Info.plist once the app is bundled, so macOS checks what it opens.

### 7. Errors
- A message deleted at the provider gives `CoreError::NotFound`, and a full disk gives `CoreError::Storage`.
- Network failures pass through, so the window can offer Retry.
