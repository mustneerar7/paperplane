# Step 06 — Tests

## What
- Tests for the title bar, the shortcuts, the second start and the finished program.

## Why
- We work on Macs, so a mistake that only shows on Windows would reach users first.

## What we want
- All that we decide is tested on every system, and only what Windows decides is checked by hand.

## Algorithm

### 1. Set-up
- Add a helper to `test_support.rs` that sets the system with `TestAppContext::set_platform_info`.
- Call it before `init`, since the shortcuts are bound there.

### 2. Title bar
- On Windows, each kind of window has the three buttons, also while the accounts are loading.
- On the Mac there are none, and the bars look as before.
- At its smallest size, no window has a button of ours under them.
- A collapsed title starts at the margin on Windows, and beside the close buttons on the Mac.

### 3. Shortcuts
- On Windows, Ctrl+C, Ctrl+V, Ctrl+Z and Ctrl+Enter copy, paste, undo and send.
- On Windows, Ctrl+A selects everything, and Ctrl+K adds a link.
- Ctrl+Left, Ctrl+Backspace and Ctrl+End work in the message, and Ctrl+Left also in the subject.
- On Windows no shortcut uses the Windows key, which one test checks for the whole keymap.
- On every system, no two actions share a shortcut in the same context.
- Labels read `⇧⌘X` on the Mac and `Ctrl+Shift+X` on Windows.

### 4. Mac-only actions
- On Windows, `Hide`, `HideOthers` and `ShowAll` are not available.

### 5. One running copy
- A second lock on the same folder fails, and works again once the first is dropped.
- Two different folders can be locked at the same time.
- The right word sends one signal, and a wrong, long or missing one sends none.
- An old port file, with nobody listening, ends the second copy within its 4 seconds.

### 6. The finished program
- `scripts/check-windows.ps1` runs the installer in CI and in every release.
- The app opens its window without a console, a second start ends with code 0, and closing the window ends it with code 0.
- The installer refuses to replace the app while it is open, and replaces it when it is closed.
- Uninstalling removes the app and keeps the mail.
- The log has no error.

### 7. By hand on Windows
- Drag, snap and double-click the bar in all four windows, and hover over maximize for Snap Layouts.
- Repeat at 150 % scaling, and between two screens with different scaling.
- Click each button at the very edge of a maximized window's corner.
- Close a compose window with the close button, and find its draft again.
- Try the shortcuts for text with a German keyboard, where AltGr types `{`, `}` and `@`.
- Start the app twice, also with the first one minimized, and see that one to the front.
- End the app in the Task Manager, and start it again.
- Install the app on a fresh Windows, such as Windows Sandbox, and start it from the Start menu.
