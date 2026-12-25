# Step 08 — macOS installer

## What
- Replacing `Paperplane.app` with the one in the release's DMG, and handing it the sign-ins.

## Why
- The app is a folder, so it can be swapped by renaming while the old version still runs.
- The Keychain lets only the exact build that saved a password read it, unless Apple issued the app's certificate.

## What we want
- One click restarts into the new version, without a prompt.
- The swap either happens fully or not at all.

## Algorithm

### 1. Where it applies
- Go up from `current_exe` to the folder that ends in `.app`.
- Give `AnnouncesOnly` outside a bundle, as with `cargo run`, and in a path with `/AppTranslocation/`.
- Do the same when the bundle or the folder around it is not writable, since we never ask for a password.
- A rename works only within one disk, so also give `AnnouncesOnly` when the updates folder is on another one.

### 2. Staging
- Use the DMG itself as the update file, so a release needs no second archive.
- Open it with `hdiutil` in a folder of our own, copy the app out with `ditto`, and close it again.
- Check the bundle with `codesign --verify --strict`, and its version against the feed's.
- Run the new program once with `--take-over` and no sign-ins, which proves that it starts on this Mac.
- That first run also gets macOS's scan of a new program out of the way.

### 3. Installing
- Rename the installed bundle into the updates folder, and then the new one into its place.
- If the second rename fails, move the old bundle back.
- Keep the old bundle until the next start, since the running process still uses it.
- Keep the bundle's current name and folder, in case the user renamed or moved it.

### 4. Handing over the sign-ins
- The old version reads its sign-ins from the Keychain, with prompts turned off.
- It starts the new program with `--take-over`, and writes them to its standard input.
- The new program deletes each one and saves it again, which makes it the owner, and then reads it back.
- Delete with `SecKeychainItemDelete`, since `SecItemDelete`, which `keyring` uses, refuses a build that is not the owner.
- They never touch the disk or the arguments of a program, where others could read them.
- If this fails, the update still counts, and macOS asks for the Keychain password instead.
- Every later version has to know `--take-over`, since the version before it uses it.

### 5. Restarting
- `restart_path()` gives the bundle's path, which GPUI opens with `open`.

### 6. Trust
- The signed feed vouches for the DMG, so the bundle needs no signature of ours.
- When we have a Developer ID, also require our team with `codesign -R`.

### 7. Still to check
- Update an app that was downloaded with a browser and opened with "Open Anyway", on a second Mac.
