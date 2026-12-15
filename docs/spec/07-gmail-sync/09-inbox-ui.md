# Step 09 — Inbox UI

## What
- A minimal two-pane window: a label sidebar and a thread list.
- Each thread opens in a message window of its own.

## Why
- It proves the sync, store and view chain works on real mail before we invest in design.

## What we want
- Clicking a label lists its threads, and clicking a thread opens its messages in a new window.
- Clicking a thread that is already open brings its window forward.
- Both update live as sync runs.

## Algorithm

### 1. Store fields
- `selected_account` holds the account in view, and two or more accounts bring a switcher.
- `labels: Loadable<Vec<Label>>` holds the sidebar items.
- `selected_label` holds the label in view.
- `threads: Loadable<Vec<ThreadSummary>>` holds the list.
- `sync_status` holds what the sync is doing.

### 2. Loading
- On `MailChanged` for the selected account, reload labels and the loaded threads.
- Open message windows reload their own thread on `MailChanged`.
- Loads run through the bridge, so they never block a frame.

### 3. Views
- The sidebar shows the labels with their unread counts, system labels first.
- `MailPage` lists the threads with their dates, and uses GPUI's `uniform_list` so thousands of rows scroll smoothly.
- `ThreadView` is the message window, and shows plain text only.

### 4. Paging
- Load 100 threads at a time.
- When the list scrolls near the end, ask for the next page using the `before` cursor.

### 5. Status
- A footer shows "Syncing 340 / 2000", "Up to date", or the last error.

### 6. Later
- Revisit gpui-component, once it targets the same GPUI release, for richer widgets.
