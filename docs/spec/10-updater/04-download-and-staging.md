# Step 04 — Download and staging

## What
- Downloading the release, checking it, and getting it ready to install.

## Why
- Unpacking and checking take seconds, and quitting must not.
- A file is safe to open only after its hash matches the signed feed.

## What we want
- By the time the state is `Ready`, only a rename or the start of an installer is left.
- A broken or cancelled download leaves nothing behind.

## Algorithm

### 1. Folder
- Add `AppPaths::updates()`, which is `updates` in the cache folder.
- Empty it when the app starts, which also removes the old version that the last install put there.
- An update that was ready when the app crashed is therefore downloaded again.

### 2. Download
- Stream the file to a temporary name in the folder, hashing it on the way.
- Stop as soon as it is longer than the feed's `size`.
- Compare the size and the SHA-256 at the end, and delete the file when either differs.
- Retry twice on a network error, from the beginning.
- Time out after 60 seconds without data, and not on the whole download, since connections differ.

### 3. Staging
- Hand the checked file to this system's installer, which unpacks and checks it further.
- The installer modules are `macos.rs`, `windows.rs` and `linux.rs`, behind `cfg(target_os)`.
- Each has `support()`, `stage(file, info)` and a type that implements `StagedUpdate`.
- Run this work with `spawn_blocking`, since it is all disk access.

### 4. Same disk
- A rename works only within one disk, so compare the device of the folder with that of the installed app.
- When they differ, stage in a hidden folder beside the installed app instead.
- Remove that folder too when the app starts.

### 5. When the app cannot replace itself
- `support()` looks at where the app runs from, and at whether it may write there.
- It gives `AnnouncesOnly` with a reason that the UI can turn into a sentence.
- The app then links to the release's page, and downloads nothing.
