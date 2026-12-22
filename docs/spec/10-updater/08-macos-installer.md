# Step 08 — macOS installer

## What
- Replacing `Paperplane.app` with the new bundle.

## Why
- The app is a folder, so it can be swapped by renaming while the old version still runs.

## What we want
- The swap takes a moment, and either happens fully or not at all.
- Only a bundle signed by our own Apple team is ever put in place.

## Algorithm

### 1. Finding the bundle
- Go up from `current_exe` to the folder that ends in `.app`.
- Outside a bundle, as with `cargo run`, give `AnnouncesOnly`.
- In a path with `/AppTranslocation/` or on a read-only disk, ask the user to move the app to Applications.
- When the folder around the bundle is not writable, link to the download instead of asking for a password.
- Without `PAPERPLANE_APPLE_TEAM`, give `AnnouncesOnly`, for the reason in step 06.

### 2. Unpacking
- A rename works only within one disk, so compare the device of the updates folder with that of the bundle.
- When they differ, stage in a hidden folder beside the bundle, and remove that at the next start.
- Unpack with the `tar` and `flate2` crates into the staging folder.
- Refuse an entry with an absolute path or `..`, a link that leaves the bundle, and anything outside `Paperplane.app`.

### 3. Checking
- Run `/usr/bin/codesign --verify --deep --strict` with a requirement passed through `-R`.
- Require Apple's Developer ID chain, the identifier `dev.paperplane.Paperplane` and our team.
- Compare the version in `Info.plist` with the feed's.
- Then remove `com.apple.quarantine` from the bundle, which module 09's plan for `LSFileQuarantineEnabled` would add.

### 4. Installing
- Rename the installed bundle into the updates folder, and then the new one into its place.
- If the second rename fails, move the old bundle back.
- Keep the old bundle until the next start, since the running process still uses it.
- Keep the bundle's current name and folder, in case the user renamed or moved it.

### 5. Restarting
- `restart_path()` gives the bundle's path, which GPUI opens with `open`.

### 6. To check first
- macOS 13 and later can stop an app from changing other apps, under App Management.
- Before building the rest, swap a signed and notarised test bundle in `/Applications` from inside itself.
- If macOS asks or refuses, keep announcing only until we have an answer, and record it in `decisions.md`.
