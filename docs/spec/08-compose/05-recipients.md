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
- Open a row with the existing `SLIDE` spring, and keep it open once shown.
- Let a row grow with its chips up to four lines, then scroll it to keep the caret in view.
- Start with the account the main window shows, and go back to it if the sender signs out.

### 2. Chips
- Turn typed text into a chip on comma, semicolon, Enter, Tab, or leaving the field.
- Keep half-typed text as text when the user switches to another app.
- With nothing typed, let Tab go on to the window, to move between fields.
- Show a chip's display name when it has one, and its address in a tooltip.
- Split a paste such as `Ana <ana@x.com>, bo@y.com` into one chip per address, also when there is one address per line.
- Show an address that does not parse as a red chip, using the theme's error colour.
- Backspace in an empty input selects the last chip, and a second Backspace removes it.
- Double-click a chip to turn it back into editable text.
- Keep only the first copy of an address that appears more than once across To, Cc and Bcc, in that order.

### 3. Autocomplete
- Search the `contacts` table from step 02 as the user types, for the From account only.
- Fill `contacts` once from all stored mail, since sync only counts messages it stores for the first time.
- Do it in the db crate's `data_steps.rs`, which runs after the migrations and counts its steps in SQLite's `user_version`.
- Match the start of the name, any word of the name, or the start of the address.
- Rank addresses the user has sent to first, then by use count, then by most recent use.
- Show up to 6 suggestions; Up and Down move, Enter or Tab accepts, Esc closes the list.
- Highlight the first suggestion, except when a whole valid address is typed, so Enter never swaps it for a longer one.
- When Enter comes before the search ends, wait for its result.
- Leave out addresses that To, Cc or Bcc already has.

### 4. Send gate
- Decide in core with `Draft::send_check`, which steps 07 and 09 call from the Send button.
- Enable Send only when there is at least one recipient and no red chip.
- Ask "Send without a subject?" when the subject is empty.
