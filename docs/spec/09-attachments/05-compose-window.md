# Step 05 — Compose window

## What
- The Attach button, the drop target and the row of files in the compose window.

## Why
- Picking and dropping are the two ways people attach files in every mail client.
- The files must stay in sight, since a wrong one cannot be taken back once sent.

## What we want
- A file is attached with one click or one drop, and removed with one click.
- The window always shows what will be sent and how big it is.

## Algorithm

### 1. Attach button
- Add `paperclip.svg`, `file.svg` and `x.svg` from Phosphor's regular set to `crates/ui/assets/icons`.
- Put the button at the right end of the format bar, before the signature dropdown.
- Bind Cmd-Shift-A to it, and name the shortcut in its tooltip.
- Open `cx.prompt_for_paths` with files allowed, folders not, and more than one at a time.
- Keep Send disabled while the picker is open, since the message may still get a file.
- Add "Attach Files…" to the app menu after "New Message".

### 2. Drop
- Accept `ExternalPaths` dropped anywhere on the window, with `on_drop` on a layer above everything else.
- Pass GPUI a mouse move when a drag follows a key press, or it ignores the drop until the mouse moves.
- Tint the window's edge with the theme's accent while files are dragged over it, with `drag_over`.
- Use no blur and no bounce for that, as everywhere in this window.
- Leave dropped folders to core, which refuses them, and say so in the error bar.

### 3. Adding
- Save the draft first when it has no id yet, through the one-at-a-time save from module 08.
- Call `ComposeService::attach` for one path after another, in the order they were picked.
- Use the same queue for removals, and do those first, so their room is free for the next file.
- Show a file as a dimmed chip from the moment it is picked until core answers.
- Keep Send disabled while any file is still being read.
- On failure, drop the chip and show the file's name and the error's user message in a bar that can be dismissed.

### 4. File row
- Show the files in a row of their own under the body, which is hidden while there are none.
- Open the row with `slide_open`, as the Cc and Bcc rows do.
- A chip shows a file icon, the name and the size, such as `report.pdf · 1.2 MB`.
- Shorten a long name in the middle, so its extension stays visible.
- An × on the chip removes the file with `ComposeService::detach`.
- Let the row wrap up to three lines, and scroll after that.
- Show the total at the row's end once there are two or more files, such as `3 files · 8.4 MB`.

### 5. Keys
- Tab reaches the row after the body, and Left and Right move between chips.
- Backspace or Delete removes the focused chip, and moves the focus to its neighbour.

### 6. Draft state
- Keep the files in the window's `Draft`, so `message() != opened` sees a new file as writing.
- A message with only a file is worth a draft, and closing it asks Save draft, Discard or Cancel.
- Reopening a saved draft shows its files from `SavedDraft`.
- Discarding a draft deletes its files with it.
- A file that is still being read counts as writing, and closing or sending waits for the queue.
- Keep the window open if one of those files then fails, so that nobody misses it.
- Signing out deletes the draft and its files, so drop their chips and say why.

### 7. Sending
- Change "Sending…" to name the size when the files are over 1 MB together, since the upload takes a while.
- The window stays locked until Gmail answers, as today.
- Show a bar while the files are over the limit, as `SendCheck::TooLarge` says, and leave Send disabled until a file is removed.

### 8. Sizes
- Add one `format_size` helper to the UI crate, which the thread window reuses in step 08.
- Use decimal units with one digit after the point above 1 MB, as Finder does.
