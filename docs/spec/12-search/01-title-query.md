# Step 01 — Title query

## What
- A query in `db` that finds an account's threads by title, and the call in `core` that runs it.

## Why
- The titles are already stored with their threads, so one `SELECT` is enough.

## What we want
- `invoice march` finds "March invoice", as each word may be anywhere in the title.
- Results come newest first and in pages, like a label's threads.

## Algorithm

### 1. Port
- Add `search_threads(account, query, limit, before)` to `MailRepository`, returning `Vec<ThreadSummary>`.
- `before` is the same `ThreadCursor` that `list_threads` takes.

### 2. Words
- Split the query at whitespace, and require every word to be in the title.
- A query without words returns no threads, and does not reach the database.
- Neither does one of more than 1,000 bytes, which no title contains and SQLite may refuse.
- Escape `\`, `%` and `_`, so that `50%` finds only titles with "50%".
- Move the escaping out of `find_contacts` into a function that both use.

### 3. Query
- Select from `threads` with one `subject LIKE '%word%' ESCAPE '\'` for each word.
- Bind the words as values, and never write them into the SQL.
- Keep the account, cursor, order and limit of `LIST_THREADS`.
- Require one message that is in neither Trash nor Spam, as `LIST_THREADS` does.
- Turn the rows into summaries with the code that `page` uses, so that labels come along.

### 4. Service
- Add `MailService::search`, which runs the query with `spawn_blocking` as `threads` does.
- Add the same search to the in-memory repository in `core/src/test_support.rs`.

## Limits
- `LIKE` ignores case for ASCII letters only, so `école` does not find "ÉCOLE".
- It matches inside words too, so `voice` finds "Invoice".
- [decisions.md](../decisions.md) records why this is not the full-text index.
