# Step 08 — Window, menus and quit

## What
- `paperplane_ui::run(core)`, which starts GPUI, installs globals, sets menus and opens the window.

## Why
- One entry point keeps the app crate tiny, and keeps all GPUI setup inside the UI crate.

## What we want
- `run` blocks until the user quits, and closing the last window quits the app.

## Algorithm

### 1. Start
- Call `gpui_platform::application().run(move |cx: &mut App| { ... })`.

### 2. Inside the run closure, in order
- Call `init(cx, core)`.
- `init` installs the theme, binds keys, registers app actions and creates the store.
- Call `cx.set_menus([...])` with an app menu containing `MenuItem::action("Quit Paperplane", Quit)`.
- Open the window with `cx.open_window(options, |window, cx| ...)`.
- In that closure, build the root view and focus the counter view.
- Call `.detach_and_log_err(cx)` on the open-window task.
- Call `cx.activate(true)` so the app comes to the front.

### 3. Window options
- Size the window at 800 by 600, centred, using `Bounds::centered` and `WindowBounds::Windowed`.
- Set the title to "Paperplane".

### 4. Closing
- Register `cx.on_window_closed(...)` to call `cx.quit()` once no windows remain.
- Drop the core handle after the run closure returns.
- Core's runtime then shuts down within its timeout.

### 5. Later
- Remember the window size and position in settings, and restore them on launch.
