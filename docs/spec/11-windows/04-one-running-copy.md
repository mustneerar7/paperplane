# Step 04 — One running copy

## What
- A second start that brings the open app to the front and ends, instead of opening another copy.

## Why
- macOS does this for apps in a bundle, while Windows starts a new process on every double click.
- Each start empties the folder of opened files and the folder of updates, which the first copy may be using.
- `DraftFiles::sweep` deletes files without a row, which can hit one that the first copy is just adding.
- Two copies would also sync the same mailbox at the same time.

## What we want
- Never two copies on the same data folder, even when both start in the same moment.
- A crash leaves nothing behind that blocks the next start.
- Copies with a different `PAPERPLANE_HOME` still run side by side.

## Algorithm

### 1. The lock
- Add `crates/app/src/instance.rs`, using only `std`, so there is no unsafe code and no new system API.
- Open `paperplane.lock` in the data folder, and call `File::try_lock` on it.
- Do it right after `logging::init`, before `build_core` opens the database or empties any folder.
- Keep the file open until the process ends, and let the system free the lock, also after a crash.
- When locking fails for another reason, such as a network folder, log it and start anyway.

### 2. The signal
- The copy with the lock listens on `127.0.0.1` with a port that the system picks, as the sign-in does.
- It writes the port and a random word to `paperplane.port`, because Windows lets nobody read a locked file.
- A second copy reads both, connects, sends the word, and ends with success.
- The first copy answers, since another program may have been given the port of a copy that crashed.
- The second copy tries for up to 4 seconds, since the first may still be starting or quitting.
- It also tries the lock again each time, and starts normally once a copy that was quitting is gone.
- A copy that is quitting no longer answers.
- If nobody answers, it logs that and ends, and never opens the database.
- The first copy reads at most 64 bytes within 1 second, and ignores a connection without the word.
- The signal carries nothing else, so another program can at most bring our window to the front.

### 3. Coming to the front
- Accept connections on a thread of their own, and pass each on through a `futures` channel.
- Give the receiver to `paperplane_ui::run`, which listens to it with `cx.spawn`.
- Activate the main window, or the last one that was opened when the main window is closed.
- Call `window.activate_window()`, which on Windows also restores a minimized window.
- Call `cx.activate(true)` too, which the Mac needs and Windows ignores.

### 4. Restarting for an update
- GPUI's restart waits for the old process to end, so the lock is free by then.
- The installer in module 10 waits for the process as well, before it opens the app.

### 5. On the Mac
- Use the same code on every system, so that it is tested where we work.
- `cargo run` then shows an installed Paperplane that is open, instead of starting a second one.
- Print that to the terminal, with the hint to set `PAPERPLANE_HOME` or quit the other copy.
