# Step 03 — Mac-only actions

## What
- Leaving out the actions and the menu bar that only a Mac has.

## Why
- On Windows, GPUI's `hide_other_apps` and `unhide_other_apps` are `unimplemented!()`, so calling them panics.
- `HideOthers` has a shortcut today, so pressing Win+Alt+H can crash the app.
- GPUI's `hide` does nothing there, so a shortcut for it would only confuse.

## What we want
- No key, menu or button on Windows can reach a GPUI function that is missing there.

## Algorithm

### 1. Actions
- In `actions::init`, answer `Hide`, `HideOthers` and `ShowAll` only on the Mac.
- Bind `cmd-h`, `cmd-alt-h` and `cmd-m` with `mac` from step 02.
- Keep `Minimize` and `Zoom` as actions everywhere, since GPUI has both on Windows.

### 2. Menu bar
- Call `menus::init` only on the Mac, since GPUI on Windows stores the menus and never shows them.
- Every item but these has a button or a shortcut without the menu bar.
- `Sign In with Google…` is in the welcome page and in Settings → Accounts.
- `Zoom` is the maximize button from step 01.
- The three hiding items and `Services` have no counterpart on Windows.

### 3. Other missing functions
- `show_character_palette` does nothing on Windows, and step 02 leaves its shortcut out.
- Check each new GPUI call for `unimplemented!()` in `gpui_platform_windows` before using it.
