# Step 04 — Startup sequence

## What
- The exact order of work in `main`, from launch to an open window.

## Why
- Order matters: logging must exist before the database opens, and core must exist before the UI.

## What we want
- Any failure before the window opens prints a clear message and exits with a non-zero code.

## Algorithm

### 1. Resolve paths
- Call `AppPaths::resolve()` and create the folders.

### 2. Start logging
- Call `logging::init(&paths)`.
- Log the app version and the data folder.

### 3. Open the database
- Call `Database::open(paths.db_file())`, which applies pragmas and runs migrations.

### 4. Build the runtime
- Call `CoreRuntime::new()`.

### 5. Build core
- Call `CoreBuilder::new(runtime)`.
- Add `.settings(db.settings())`.
- In M1, add `.accounts(...)` and `.secrets(...)` here too.
- Finish with `.build()`.

### 6. Run the UI
- Call `paperplane_ui::run(core)`, which blocks until quit.

### 7. Exit
- Log "shutdown complete".
- Return `Ok(())`.
- On macOS `run` never returns: AppKit exits the process right after GPUI's quit hooks. Core stops inside the UI's quit hook and logs "core stopped", which is the last line on macOS. "shutdown complete" only appears on platforms where `run` returns.

### Failures
- `main` returns `ExitCode` and runs the steps in a `run() -> anyhow::Result<()>`.
- A failure is printed once, as `{error:#}` (every context on one line). It goes through `tracing` when logging is up, so it reaches the log file too, and to stderr before that.
- Let `Database` go out of scope before `run`, so core holds the only pool and SQLite closes cleanly at quit.

### 8. Rules
- Do no network work during startup, so the window opens even when offline.
- Keep startup under 300 ms on a warm launch, measured in the log.
