# Module 07 — Gmail inbox sync (M2)

## What we are building
- Downloading a Gmail account's labels and recent messages into SQLite, then keeping them current.
- A plain inbox list in the window, to prove the data flows through.

## Why
- A local copy makes the app fast, searchable and usable offline.
- Gmail's `historyId` lets us fetch only changes after the first sync.

## What we want
- The first sync shows the newest inbox threads within seconds, and older mail fills in after.
- New mail appears within about a minute while the app is open.
- Restarting resumes from the stored `historyId` instead of starting over.

## Scope limits for M2
- Read-only: no sending, archiving, labelling or marking read.
- Sync the last 90 days or 2,000 messages first, whichever is smaller.
- Search UI waits for M3, although FTS5 tables are filled from the start.

## Steps
- [01 — Mail schema](01-mail-schema.md)
- [02 — Mail repository](02-mail-repository.md)
- [03 — Gmail API client](03-api-client.md)
- [04 — Label sync](04-labels.md)
- [05 — Initial sync](05-initial-sync.md)
- [06 — Incremental sync](06-incremental-sync.md)
- [07 — Message content](07-message-content.md)
- [08 — Sync scheduler](08-scheduler.md)
- [09 — Inbox UI](09-inbox-ui.md)
- [10 — Tests](10-tests.md)
