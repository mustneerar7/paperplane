# Step 11 — Tests

## What
- Tests for the schedule, the feed, the download, each installer and the restart.

## Why
- A broken updater cannot be fixed by an update, so its users have to reinstall by hand.

## What we want
- Every way to refuse an update has a test, and none of them goes online.

## Algorithm

### 1. Core
- With a fake `Updater` and paused time, the first check comes after 30 seconds and the next after 6 hours.
- Getting the focus after a long sleep checks at once.
- Two calls of `check_now` run one check.
- With automatic downloads off, a new version stops at `Available`.
- A failed background check keeps the earlier state, and a failed `check_now` gives `Failed`.

### 2. Feed
- Serve the feed from `wiremock`, signed in the test with a throwaway key.
- A good signature from either key passes.
- A changed byte, another key, a missing signature and a legacy signature are refused.
- An equal and an older version give no update, and `0.1.100` is newer than `0.1.99`.
- An unknown `schema`, a feed over 64 KB and a redirect to plain HTTP fail.
- A missing target, a newer `min_os` and a 404 give no update.
- Allow plain HTTP only for the fake server, through a setting that exists only in tests.

### 3. Download
- A wrong hash, a short file and a file longer than `size` are refused, and leave no file.
- A dropped connection retries, and then succeeds.
- Starting the app empties the updates folder.

### 4. macOS installer
- Swapping two small fake bundles in a temporary folder leaves the new one in place.
- When the second rename fails, the old bundle is back.
- A bundle with a wrong version is refused, and so is one whose program does not start.
- The new version gets the sign-ins, and a program that hangs is stopped.
- A translocated path and a read-only folder give `AnnouncesOnly`.

### 5. Linux and Windows installers
- Replacing a fake AppImage keeps its name and permissions.
- The Windows installer's arguments are right with and without a restart.
- `scripts/check-windows.ps1` updates the running app on GitHub's Windows, and checks that it opens again.

### 6. UI
- Using `TestAppContext`, each `UpdateState` shows its own text and buttons in About.
- "Restart to update" is disabled while a message is being sent, and works again afterwards.
- Quitting with a ready update saves the drafts, and installs only after core has stopped.
- Without an updater, there is no menu item and no switch.

### 7. Manual check before each first
- Install version A from its DMG, publish version B in a test repository, and update from A to B.
- Check that B opens, keeps the account and its mail, and does not ask for the Keychain password.
- Repeat with a draft open, with no network, with a full disk, and by quitting instead of restarting.
- Do the same on Windows and Linux before their first release with an updater.
