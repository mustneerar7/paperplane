# Step 02 — Core service

## What
- The `Updater` port, the `UpdateService` and the state the UI shows.

## Why
- Core already owns every schedule and every background task, and tests can fake its ports.
- The rules on when to check and what to announce are the same on every system.

## What we want
- Core decides when to check, and knows nothing about HTTP, bundles or installers.
- The UI can draw every situation from one value.

## Algorithm

### 1. Port
- Add `Updater` to `ports.rs`, returning a `ProviderFuture` from its slow methods.
- `support()` says `Installs`, or `AnnouncesOnly` where the app cannot replace itself.
- `check()` gives the newer release as an `UpdateInfo`, or `None` when this version is the latest.
- `stage(info, progress)` downloads and checks the release, and gives an `Arc<dyn StagedUpdate>`.
- `UpdateInfo` holds the version, the address of its release notes and the size of the download.

### 2. Staged update
- `StagedUpdate::restart_path()` gives what to open after a restart, or `None` when the installer does that.
- `StagedUpdate::install(restart: bool)` puts the new version in place, and must be quick.
- It must not need `Core`, since it runs after core has stopped.

### 3. State
- `UpdateState` is `Off`, `Idle`, `Checking`, `Available`, `Downloading`, `Ready` or `Failed`.
- `Idle` holds when the last successful check was.
- `Available` is for announcing only, or for a user who turned automatic downloads off.
- `Downloading` holds the percentage done, and `Ready` holds the release.
- Emit `CoreEvent::UpdateChanged(UpdateState)` on every change, so at most once per percent.
- Keep an available or ready update on show while a check runs.

### 4. Service
- `core.updates()` gives `state()`, `check_now()`, `download()`, `staged()`, `catch_up()` and `set_automatic(bool)`.
- Save the choice under `SettingKey::AutomaticUpdates`, which is on until the user turns it off.
- With it off, the app still checks and announces, but downloads only when asked.

### 5. Schedule
- Check 30 seconds after the start, so it does not compete with the first sync.
- Check again every 6 hours, plus up to 30 minutes of jitter.
- After a check that failed, try again in 30 minutes.
- Check when a window gets the focus, through `catch_up`, and the last check is over 6 hours old by the wall clock, since timers stop in sleep.
- Run one check at a time, and let `check_now` join the one that is running.
- Stop checking once an update is `Ready`, except when a day has passed, so a long session still gets the latest.
- Replace a ready update only after the newer one is staged.
- Drop a ready update when its release was taken back, so a bad one is not installed.

### 6. Errors
- Add `CoreError::UpdateRejected` for a bad signature, a wrong hash or a broken file.
- Its message is "This update could not be verified, so it was not installed."
- Log a failed background check and return to the earlier state, since the user did not ask for it.
- Show `Failed` only after `check_now`, `download` or a rejected update.
