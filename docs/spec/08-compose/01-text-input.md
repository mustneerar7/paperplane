# Step 01 — Text input

## What
- A single-line text input component for addresses and the subject.
- The shared text-editing core that the rich editor in step 03 builds on.

## Why
- The UI has buttons, dropdowns and icons, but nothing that takes typed text.
- GPUI 0.3 gives the platform hooks for typing and IME, not a finished input.

## What we want
- Typing, selecting, copying and pasting behave like any native macOS field.
- Input methods such as Japanese and emoji entry work through the standard IME window.

## Algorithm

### 1. Component
- Add `TextInput` to `crates/ui/src/views/components` as an entity that holds its text and selection.
- Implement GPUI's `EntityInputHandler` on it, so the platform routes typed text and IME marks to it.
- Draw the text with the theme's body font, the selection with the theme's selection colour and a blinking caret.

### 2. Editing
- Support insert, Backspace, Delete, and Option and Cmd variants that act on words and lines.
- Support Left, Right, Home and End, with Shift to extend the selection.
- Support Cmd-A, Cmd-C, Cmd-X and Cmd-V through GPUI's clipboard, as plain text.
- Keep the caret visible by scrolling the text sideways when it runs past the field's width.
- Double-click selects a word, and triple-click selects the whole field.

### 3. Events
- Emit `Changed` after every edit and `Submitted` on Enter, so owners react without polling.
- Emit `Blurred` when focus leaves, so recipient fields can turn leftover text into a chip.
- GPUI also reports focus leaving when the window stops being active, so `Blurred` fires on an app switch too.

### 4. Placeholder
- Show a placeholder in `text_muted` while the field is empty.
