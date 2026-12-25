# Step 05 — UI and restart

## What
- Showing the updater's state, and restarting into the new version.

## Why
- An update should be easy to take, and just as easy to ignore.
- On macOS the process ends inside GPUI's quit hook, so the install has to happen in there.

## What we want
- One click restarts into the new version, with every draft saved.
- A user who never clicks still gets the update at the next quit.

## Algorithm

### 1. Menu
- Add "Check for Updates…" to the Paperplane menu, below Settings.
- It opens Settings → About and calls `check_now`, so the answer has a place to show.
- Leave it out when the state is `Off`.

### 2. Settings → About
- Start with one row from the left: the logo, the name, the version and the tagline, which wraps in a small window.
- Below that, show "Paperplane is up to date", the progress, the new version or the error.
- Offer "Restart to update" when ready, "Download" when available, and "Try again" after a failure.
- When the app only announces, ask the user to replace it by hand and link to the release's page.
- Link "What's new" to `notes_url`, and open it in the browser.
- Below all that, show the running version's notes as "What’s new".
- When there is a new version, show its notes instead, as "What’s new in" that version.
- The running version's notes are built into the app through `PAPERPLANE_RELEASE_NOTES`, so they need no network.
- Draw the notes with the renderer for HTML mail, which has no images, scripts or forms.
- Leave the section out when there are no notes, as in a local build.
- Add the switch "Download updates automatically", unless the app only announces.
- Windows and Linux may show no menu bar, so everything is reachable from this page.

### 3. Main window
- When an update is ready, show a small "Restart to update" button at the bottom of the sidebar.
- When one is only available, show "Update available" there, which opens Settings → About.
- Show no dialog, badge or animation, and nothing at all while it checks or downloads.

### 4. Before restarting
- Keep the button disabled while any compose window is sending, with "Waiting for a message to send" as its tooltip.
- `ComposeView::windows` lists the windows, and `Activity::is_sending` tells which are sending.
- A compose window notifies the store when it starts and stops sending, so the button follows.
- Drafts need no question, since `ComposeView::save_all` saves them and they stay under Drafts.

### 5. Restarting
- Remember in a GPUI global that a restart was asked for.
- When `restart_path()` gives a path, pass it to `cx.set_restart_path` and call `cx.restart()`.
- GPUI then starts a script that waits for this process to end before it opens the path.
- When it gives `None`, call `cx.quit()`, since the installer starts the new version.

### 6. Installing in the quit hook
- Take the staged update from core before `AppStore::release`.
- Save the drafts and release the store as today, and install inside the future that the hook returns.
- GPUI polls that future after it has dropped the windows, so core has stopped and the database is closed.
- GPUI waits 200 ms for these futures, so do the install in one go, without an `await`.
- If the install fails, log it and let the app quit, since the old version is still in place.

### 7. After an update
- Show nothing special at the next start, and let About show the new version and its notes.
