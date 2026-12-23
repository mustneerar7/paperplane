# Step 09 — Windows installer

## What
- An NSIS installer that serves both the first install and every update.

## Why
- Windows does not let a running program's file be replaced, so something else has to do it.

## What we want
- An update shows no window and no admin prompt.
- The app opens again by itself after "Restart to update".

## What exists
- `packaging/windows/installer.nsi` does part 2 below and `/S`, and `scripts/build-windows.ps1` builds it.
- If the app is open, it asks the user to close it, and with `/S` it gives up.
- Missing are `/PID`, `/RELAUNCH`, everything in the app itself, and signing.

## Algorithm

### 1. Before this step
- Build and test the app on `windows-latest` in CI.
- Check that `keyring` stores tokens in the Windows Credential Manager.
- Check fonts, the title bar, the menus' actions and the send-off on a real Windows computer.

### 2. Installer
- Install for the current user in `%LOCALAPPDATA%\Programs\Paperplane`, which needs no admin rights.
- Keep this apart from the data folder, so uninstalling does not delete mail.
- Add a Start menu entry and an uninstaller, and store the version for Windows' list of apps.
- The update file in the feed is this same installer.

### 3. Options
- `/S` is NSIS's own silent mode.
- `/PID=<id>` waits up to 30 seconds for that process to end, and then gives up without changing anything.
- `/RELAUNCH` starts the app at the end.
- Unpack beside the installed files first, and swap by renaming, so a failure leaves the old version.

### 4. Staging
- Keep the checked installer in the updates folder, as there is nothing to unpack.
- When signing is set up, also check its Authenticode signature and publisher.

### 5. Installing
- `install` starts the installer with `/S`, this process's id and, for a restart, `/RELAUNCH`.
- Start it detached, so it outlives the app.
- `restart_path()` gives `None`, since the installer opens the app.
- A second copy of the app keeps the files locked, so the installer gives up and the next check tries again.

### 6. Where it does not apply
- When the program does not run from the folder the installer wrote, give `AnnouncesOnly`.

### 7. Signing
- An unsigned installer gets a SmartScreen warning when a browser downloads it.
- Compare the certificates on offer before this step, since who may buy them differs by country.
