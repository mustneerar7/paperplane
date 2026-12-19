# Step 09 — Compose window

## What
- Replacing the placeholder `ComposeView` with the real window that hosts steps 01 to 08.

## Why
- The window is where every part of the composer meets the user.

## What we want
- Everything for one message fits in one window, with Send always in reach.
- The window keeps today's 720×560 default size and 480×360 minimum.

## Algorithm

### 1. Layout
- Keep Send at the right end of the title bar, where step 07 put it.
- Below the title bar, show the header rows from step 05, each 32px tall, with no visible line between them.
- Below the headers, show the format bar on the theme's tinted background.
- Fill the rest with the body editor from step 03, which scrolls on its own.

### 2. Format bar
- Show H1, H2, Bold, Italic, Underline, Strikethrough, bulleted list, numbered list, Quote and Link.
- Show each button as active when the caret or whole selection has that format.
- Move the signature dropdown from step 06 to the right end, from its own row above the body.

### 3. Shortcuts
- Tab and Shift-Tab move between fields, and Cmd-Enter already sends since step 07.
- Cmd-Z and Cmd-Shift-Z undo and redo in the focused field.
- Cmd-W closes, asking Save draft, Discard or Cancel if anything was typed.
- Close silently when nothing was typed, and delete the empty draft.

### 4. Opening
- Keep `ComposeView::open` for a new message and `open_reply` from step 08 for the others.
- Focus To for a new message or a forward, and the body for a reply.
- Reopen a saved draft when its row in the Drafts list is opened.

### 5. Autosave
- Save the open draft 2 seconds after the last edit, and when the window closes with Save chosen.
- Save the id of the signature in the body with the draft, so reopening it shows the right name.
- Use the draft id step 07 keeps in the window, and delete the draft once it is discarded.

### 6. Errors
- Keep the bar for send failures under the title bar, from step 07.
- Use no blur and no bounce in any of the window's motion.
