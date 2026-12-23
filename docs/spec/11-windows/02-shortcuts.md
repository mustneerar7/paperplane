# Step 02 — Shortcuts

## What
- Shortcuts with Ctrl on Windows, the usual Windows keys for moving through text, and labels that match.

## Why
- `cmd-` means the Windows key there, which Windows mostly keeps for itself.
- Replacing the prefix everywhere is not enough, since Ctrl+A, Ctrl+E, Ctrl+K and the arrows already have other meanings.
- Tooltips spell out `⌘`, which is not on a PC's keyboard.

## What we want
- Each shortcut does what a Windows user expects, and each label names the key that works.
- The Mac's shortcuts stay exactly as they are.

## Algorithm

### 1. One way to bind
- Add `crates/ui/src/keys.rs`, with `shared`, `mac` and `other`, which each take keys, an action and a context.
- `shared` binds on every system, `mac` on the Mac only, and `other` everywhere else.
- Write `secondary-` in `shared`, which GPUI reads as Cmd on the Mac and Ctrl elsewhere.
- Build these with `KeyBinding::load`, since `KeyBinding::new` does not know `secondary-` and panics on it.
- Decide by `cx.platform_info().os`, so a test on the Mac can check the Windows keys.

### 2. Shared
- Move every `cmd-` shortcut to `secondary-`, apart from those listed below.
- This covers copy, cut, paste, undo, select all, send, the mailboxes, replies, formats and settings.
- Ctrl+Alt+1, 2 and 0 type a character on some keyboards, where GPUI lets the character win.

### 3. Mac only
- Every `alt-` shortcut with an arrow, Backspace or Delete.
- Every `cmd-` shortcut with an arrow, Backspace or Delete.
- `ctrl-a`, `ctrl-e` and `ctrl-k`, which would take Select All and Add Link away.
- `ctrl-cmd-space`, as Windows opens its own emoji panel with Win+Period.
- `cmd-m`, `cmd-h` and `cmd-alt-h`, which step 03 explains.

### 4. Windows and Linux only
- Ctrl+Left and Ctrl+Right move by a word, and with Shift they select it.
- Ctrl+Backspace and Ctrl+Delete delete a word.
- Ctrl+Home and Ctrl+End go to the start and end of a message, and with Shift they select up to there.
- Ctrl+Y repeats what was undone, beside Ctrl+Shift+Z.
- F5 checks for new mail, which otherwise needs a trackpad or Ctrl+R.
- Home, End, Shift+Home and Shift+End already work and stay shared.

### 5. Labels
- Add `keys::label(action, cx)`, which finds the first shortcut bound to an action and writes it out.
- Write it as `⇧⌘X` on the Mac, as today, and as `Ctrl+Shift+X` elsewhere.
- GPUI's own display writes `ctrl-shift-X`, so format the modifiers ourselves.
- Use it in `format_bar.rs`, `list_options.rs`, `compose/files.rs` and `thread/files.rs`.
- An action without a shortcut then has no label, and a changed shortcut cannot leave an old label behind.

### 6. Existing tests
- Write `secondary-` in `simulate_keystrokes`, which already understands it.
- Set the system to the Mac in the tests of Mac-only keys, so that they also pass on Windows.
