# Module 12 — Search (M7)

## What we are building
- A search field in the app bar that lists the threads whose title contains what is typed.

## Why
- The only way to find a thread today is to scroll through its label.
- People often remember a word of the title, so titles alone already help a lot.

## What we want
- Cmd+F, a word, and the thread is on screen, with no key to press in between.
- Results look and behave like any other list of threads.
- Search works offline and never waits for the network.

## How it works
- A thread's title is `threads.subject`, which is the subject its row shows.
- `db` finds the titles, `core` passes the call on, and `ui` shows the result in the list it already has.
- `gmail` does not change, and neither does the schema.

## Scope limits for M7
- Titles only, so no senders, message text, labels or file names.
- One account at a time, the selected one.
- Only mail stored on this computer, which leaves out older mail that was never downloaded.
- No Trash or Spam, and none of the drafts saved here.
- No operators such as `from:`, no highlighted matches, no ranking and no search history.

## What already exists
- `list_threads` pages through threads newest first, and hides Trash and Spam.
- `threads_by_newest` indexes an account's threads in that order.
- `find_contacts` in `db/src/repo/compose.rs` already escapes typed text for `LIKE`.
- `ThreadList` in `ui/src/views/pages/mail.rs` draws rows, their actions and the next page.
- `TextInput` is the single-line field, and it emits `Changed` as the user types.
- `messages_fts` indexes subjects, senders and text, but nothing reads it yet, and this module does not either.

## Steps
- [01 — Title query](01-title-query.md)
- [02 — Search field and results](02-search-ui.md)
- [03 — Tests](03-tests.md)

## Delivery order
- Step 01 first, since it can be tested without a window, and then step 02.
- Step 03's tests are written with the step they cover.

## Open questions
- Should a later version also ask Gmail, so that mail that was never downloaded is found?
- Should Trash and Spam be searched when one of them is the open label?
