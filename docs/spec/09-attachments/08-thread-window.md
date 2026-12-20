# Step 08 — Thread window

## What
- Showing a message's files in the thread window, with ways to open and save them.

## Why
- The list and the download from steps 06 and 07 do nothing until the reader can reach them.

## What we want
- A message's files sit right under its text, with their names and sizes.
- Opening and saving each take one click, and show that they are working.

## Algorithm

### 1. Row of files
- Under each message's body, show one chip per file from `MessageBody::attachments`.
- Show nothing for an empty list.
- Ask `MailService::attachments` when the list is `None`, and show nothing until it answers.
- If that fails, show nothing and ask again the next time the thread is opened.
- Wait for the message's text before showing its files, so the text does not push them down.
- Share the chip from step 05 as the component `file_chip`, which takes what goes at its end.
- Put inline parts after the others, and keep the message's order within each group.
- Let the chips wrap, since a message can carry many files.

### 2. Open
- A click on a chip calls `MailService::open_attachment` through the bridge.
- Dim the chip and show a small spinner on it until core answers.
- Then open the file, or reveal it in Finder, as step 07 decides.
- A chip that only reveals says so in its tooltip, such as "Show setup.command in Finder".
- A second click while it downloads does nothing.

### 3. Save
- Add `download-simple.svg` from Phosphor, as a button that appears on a chip under the pointer or selected by key.
- Keep its room on the chip free, so nothing moves, and put the spinner there while a file downloads.
- It opens `cx.prompt_for_new_path` in the Downloads folder, with the file's name filled in.
- Then call `MailService::save_attachment_as` with the chosen path.
- With two or more files, show "Save all…" at the row's end.
- "Save all…" picks a folder with `cx.prompt_for_paths`, and calls `MailService::save_attachments`.
- Reveal the saved file, or the first of several, in Finder when it is done.
- Open one panel at a time.

### 4. Keys
- Tab goes from one message's files to the next one's, and scrolls to them.
- The answer buttons stay out of the Tab order, since they have their own shortcuts.
- Left and Right move between chips, as in the compose window.
- Enter or Space on a chip opens it, and Cmd-S saves it.
- Outline the selected chip only after a key press, since a click shows which file it meant.

### 5. Errors
- Name the file and say why it failed under the row, with a Retry button, as a failed answer does today.
- Retry saves to the place already chosen, without asking again.
- Keep the error with its message, so other messages in the thread are not disturbed.
- A file that is gone at the provider says so, with Dismiss in place of Retry.

### 6. Reloading
- Keep a download running when the thread reloads, and drop it when the window closes.

### 7. Look
- Use the theme's tinted background for a chip, as the format bar does, and no shadow.
- Use no hover lift, no blur and no bounce.
- In a light page drawn for mail with its own colours, keep the chips on the window's own theme.
