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
- Show nothing for an empty list, and nothing while the list is `None`.
- Reuse the chip from step 05 without its ×, and the same `format_size`.
- Put inline parts after the others, as step 06 sorts them.
- Let the chips wrap, since a message can carry many files.

### 2. Open
- A click on a chip calls `MailService::open_attachment` through the bridge.
- Dim the chip and show a small spinner on it until core answers.
- Then open the file, or reveal it in Finder, as step 07 decides.
- A chip that only reveals says so in its tooltip, such as "Show in Finder".
- A second click while it downloads does nothing.

### 3. Save
- Add `download-simple.svg` from Phosphor, as a button that appears on a chip when the pointer is over it.
- It opens `cx.prompt_for_new_path` in the Downloads folder, with the file's name filled in.
- Then call `MailService::save_attachment_as` with the chosen path.
- With two or more files, show "Save all…" at the row's end.
- "Save all…" picks a folder with `cx.prompt_for_paths`, and calls `MailService::save_attachments`.
- Reveal the saved file, or the first of several, in Finder when it is done.

### 4. Keys
- Tab reaches the chips after the message's answer buttons.
- Enter or Space on a chip opens it, and Cmd-S saves it.

### 5. Errors
- Say why a download failed under the row, with a Retry button, as a failed answer does today.
- Keep the error with its message, so other messages in the thread are not disturbed.
- A file that is gone at the provider says so, and has no Retry.

### 6. Reloading
- The window already reloads on `MailChanged`, which brings in a list stored by step 06.
- Keep a download running when the thread reloads, and drop it when the window closes.

### 7. Look
- Use the theme's tinted background for a chip, as the format bar does, and no shadow.
- Use no hover lift, no blur and no bounce.
- In a light page drawn for mail with its own colours, keep the chips on the window's own theme.
