# Step 09 — Inbox UI

## What
- A minimal two-pane window: a label sidebar and a thread list, plus a plain message pane.

## Why
- It proves the sync, store and view chain works on real mail before we invest in design.

## What we want
- Clicking a label lists its threads, and clicking a thread shows its messages.
- Both update live as sync runs.

## Algorithm

### 1. Store fields
- `selected_account` holds the account in view.
- `labels: Loadable<Vec<Label>>` holds the sidebar items.
- `selected_label` holds the label in view.
- `threads: Loadable<Vec<ThreadSummary>>` holds the list.
- `open_thread` holds the thread being read.
- `sync_status` holds what the sync is doing.

### 2. Loading
- On `MailChanged` for the selected account, reload labels and the current thread page.
- Loads run through the bridge, so they never block a frame.

### 3. Views
- `SidebarView` shows the labels with their unread counts.
- `ThreadListView` uses GPUI's `uniform_list` so thousands of rows scroll smoothly.
- `MessageView` shows the messages of the open thread.

### 4. Paging
- Load 100 threads at a time.
- When the list scrolls near the end, ask for the next page using the `before` cursor.

### 5. Status
- A footer shows "Syncing 340 / 2000", "Up to date", or the last error.

### 6. Later
- Revisit gpui-component, once it targets the same GPUI release, for richer widgets.
