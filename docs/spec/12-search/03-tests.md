# Step 03 — Tests

## What
- Tests for the query, the store and the search field.

## Why
- Search shares its state with the thread list, so a mistake here can break ordinary browsing.

## What we want
- Both kinds of list keep working when the user moves between them.

## Algorithm

### 1. Query
- One word, part of a word, and two words in either order find a title.
- ASCII case does not matter, while `école` does not find "ÉCOLE".
- `%`, `_`, `\` and `'` match only themselves.
- An empty query and one of spaces return nothing.
- Pages cover every match once, also when threads share a time.
- Threads of another account, and those only in Trash or Spam, stay out.
- A thread with one message in Trash and another in the Inbox is found.
- An archived thread is found.
- A thread is found by the title its row shows, and not by a reply's different subject.
- A title that changes when an older message arrives is found by its new words only.
- With 50,000 messages, a search takes under 100 ms, both when every title matches and when none does.

### 2. Store
- Typing replaces the list with the results, and clearing the text brings the label back.
- Only the last of several quick searches shows.
- Changing the text while the old list has more pages still shows the new results.
- `MailChanged` updates the results, and neither ends the search nor opens the Inbox.
- The end of the results never asks the provider for older mail.
- Deleting removes a thread from the results, while archiving and taking off a label keep it.
- A deletion that Gmail refuses brings the thread back into the results.
- Loaded pages stay when mail changes, and when only a space is typed.
- From an empty label, the list waits for the results before it says that nothing was found.

### 3. View
- `secondary-f` and the button open the field with the focus in it.
- Escape, the X, a label in the sidebar and `secondary-1` each close it.
- The sidebar's label closes the search also when it is the one that was open.
- `secondary-2` works right after Escape.
- A search without results shows both lines of text.
- Changing the account closes the search and clears the field.
- Text that an input method is still composing is not searched for.
- Each search starts at the top of the list, while opening the field leaves the list where it was.
- Opening a result keeps the search, and Escape still closes it afterwards.
- Drafts saved here stay out of the results, and are back once the search ends.
- While signed out, the shortcut does nothing.
- The field is in the middle of the page, clear of the buttons, on the Mac and on Windows.

### 4. By hand
- Search a real mailbox while a sync runs, and see that typing stays smooth.
- Drag the window by the app bar beside the field, and select text in the field without moving it.
- Type with an input method, such as Pinyin, and check that the results follow the finished text.
