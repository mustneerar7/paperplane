# Step 02 — Search field and results

## What
- A search button in the app bar, the field it opens, and the results in place of the thread list.

## Why
- The thread list already has rows, actions and paging, so results need no list of their own.

## What we want
- Results follow the typing without flashing an empty page between two letters.
- Closing the search brings back the label that was open.

## Algorithm

### 1. Store
- Add `search: Option<String>` to `MailState`, where `None` means that the field is closed.
- While it holds a word, `threads` holds the results, and otherwise it holds the label's threads.
- `reload_threads` and `load_more` call `search` instead of `threads` while there is a word.
- Results then also follow `MailChanged`, since that already reloads the list.

### 2. Typing
- Search on every `Changed`, without a delay, as a query over 25,000 threads took about 10 ms at worst.
- Keep the old rows until the new ones arrive, and do not go back to `Loadable::Loading`.
- Clearing the text loads the label anew, as picking it in the sidebar does.
- Wait while an input method is still composing the text.
- Ask for one page after the text changes, and not for as many threads as the last list had.
- Set `has_more` to false until the results arrive, or the old list could ask for its next page and replace the search.
- Never fetch older mail from the provider for a search.

### 3. The label underneath
- Keep `mail.label`, so that closing the search can return to it.
- `selected_label` returns `None` while results show, so the sidebar marks no label.
- `apply_labels` must check `mail.label` itself, or it would take that `None` for a deleted label and open the Inbox.
- `label_thread` must not drop a thread from the results when a label comes off it.
- Archiving keeps a thread in the results, and deleting removes it.
- Offer Archive for the results that are in the Inbox.

### 4. Opening and closing
- Add a `Search` action on `secondary-f`, handled by `RootView` so that other windows ignore it.
- Add "Search…" to the Mailbox menu, and a magnifying glass before the theme button while the field is closed.
- Add Phosphor's `magnifying-glass.svg` to the icons.
- `Search` while the field is open focuses it and selects its text.
- Escape and the field's X close it, and so do picking any label and changing the account.
- Escape closes an open menu first, and the search only when pressed again.
- `select_label` returns early for the open label today, so it must first check for a search.
- Give the focus back to `RootView` on closing, or its shortcuts stop working.

### 5. App bar
- The field takes the place of the title, with the small, faint placeholder "Search titles".
- It is in the middle of the page, not counting the sidebar, and moves aside only for the buttons at the end of the bar.
- Let `app_bar` and `page_layout` take either a title or an element to center.
- Give the field a short line, since the caret is as tall as the line.
- A press anywhere in the field puts the caret in it.
- Pressing the field must not drag the window, so it occludes the bar as the theme button does.

### 6. Results
- An empty or blank field shows the label's threads.
- Give the list an id with its query, so that each search starts at the top.
- Without results, show the magnifying glass and "No titles match “invoice”".
- Add "Only mail on this computer is searched." below it, so nobody takes it for all of Gmail.
- Opening a thread leaves the search as it is.
