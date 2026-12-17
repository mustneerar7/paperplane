# Step 05 — Recipients

## What
- The From, To, Cc and Bcc fields, address chips and autocomplete.

## Why
- Cc and Bcc are needed for everyday work mail, and chips make mistyped addresses obvious before sending.

## What we want
- To is always shown, and Cc and Bcc are one click or shortcut away.
- An invalid address can never be sent.

## Algorithm

### 1. Fields
- Show the rows in the order From, To, Cc, Bcc, Subject.
- Show From only when more than one account is signed in, as a dropdown of their addresses.
- Put "Cc" and "Bcc" text buttons at the right end of the To row.
- Cmd-Shift-C shows and focuses Cc, and Cmd-Shift-B does the same for Bcc.
- Show rows with the existing collapse/expand animation, and never hide a row that holds a recipient.

### 2. Chips
- Turn typed text into a chip on comma, semicolon, Enter, Tab, or leaving the field.
- Show a chip's display name when it has one, and its address in a tooltip.
- Split a paste such as `Ana <ana@x.com>, bo@y.com` into one chip per address.
- Show an address that does not parse as a red chip, using the theme's error colour.
- Backspace in an empty input selects the last chip, and a second Backspace removes it.
- Double-click a chip to turn it back into editable text.
- Keep only the first copy of an address that appears more than once across To, Cc and Bcc.

### 3. Autocomplete
- Search the `contacts` table from step 02 as the user types, for the From account only.
- Fill `contacts` once from mail stored before step 02, since sync only counts messages it stores for the first time.
- Match the start of the name, any word of the name, or the start of the address.
- Rank addresses the user has sent to first, then by use count, then by most recent use.
- Show up to 6 suggestions; Up and Down move, Enter or Tab accepts, Esc closes the list.

### 4. Send gate
- Enable Send only when there is at least one recipient and no red chip.
- Ask "Send without a subject?" when the subject is empty.
