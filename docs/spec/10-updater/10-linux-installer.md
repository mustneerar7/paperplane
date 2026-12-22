# Step 10 — Linux installer

## What
- Updating the AppImage in place.

## Why
- An AppImage is one file that the user owns, so the app can replace it by itself.
- Every other format belongs to a package manager, which must stay in charge.

## What we want
- The user's launcher and shortcuts keep working after an update.

## Algorithm

### 1. Before this step
- Build and test the app on the oldest Ubuntu we want to support, since its glibc sets the limit.
- Check that `keyring` finds a Secret Service, and what the user sees when there is none.
- Check the window on both Wayland and X11.

### 2. Building
- Build `Paperplane-<version>-x86_64.AppImage`, with a desktop file and the icon.
- Attest it like every other file, and list it in the feed as `linux-x86_64`.

### 3. Finding the file
- Read the AppImage's path from `$APPIMAGE`, which its runtime sets.
- Do not use `current_exe`, which points into a temporary mount.
- Without `$APPIMAGE`, or when its folder is not writable, give `AnnouncesOnly`.

### 4. Staging
- Copy the checked file to a hidden temporary name beside the AppImage.
- Give it the permissions of the current one, and make sure it is executable.

### 5. Installing
- Rename it over the current file, which replaces it in one step.
- The running copy keeps the old file open, so it can finish quitting.
- Keep the current file name even when it contains a version, so shortcuts still work.

### 6. Restarting
- `restart_path()` gives `$APPIMAGE`, since GPUI's default is the path inside the mount.
- GPUI's restart script needs `bash`, so check that the desktops we support have it.
