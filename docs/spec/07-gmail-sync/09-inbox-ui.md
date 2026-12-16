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
- `sync` holds whether each account is syncing, and its last error.

### 2. Loading
- On `MailChanged` for the selected account, reload labels and the loaded threads.
- Open message windows reload their own thread on `MailChanged`.
- Loads run through the bridge, so they never block a frame.

### 3. Views
- The sidebar shows the labels with their unread counts, system labels first.
- `MailPage` lists the threads with their dates, and uses GPUI's `uniform_list` so thousands of rows scroll smoothly.
- A dot at the start of a thread is yellow if it is starred, and otherwise marks it unread. Unread subjects are bold as well.
- A three-dot menu in the app bar hides or shows the preview text under each subject, and the choice is saved. The text slides in and out, and the same rows stay in view.
- Pointing at a thread slides in its actions from the right: delete, reply, archive (in the inbox), star, and read or unread. They stay away while the list scrolls.
- In the trash, restore takes the place of delete, and always brings the thread back to the inbox.
- Pulling the list down from its top with two fingers and letting go checks for new mail, as Cmd+R does. An arrow above the list spins until the check ends. A swipe that began further down only scrolls.
- An action shows at once, and is taken back if Gmail refuses it. Storage changes only after Gmail did.
- If the account was signed in for reading only, the app bar's warning offers to sign in again.
- Reply opens the compose window, which is still empty.
- `ThreadView` is the message window. It draws HTML mail with the `html` module, and other mail as plain text.
- The message window's title shrinks as the page scrolls until it sits beside the close buttons, and stays there. Let go in between, it settles at the nearer end.
- Mail that brings its own colours gets a light page in dark mode, since senders pick them for one.

### 4. Paging
- Load 100 threads at a time.
- When the list scrolls near the end, ask for the next page using the `before` cursor.

### 5. Status
- While an account's mail is not arriving, the app bar shows a warning. Clicking it opens a menu with the reason and a way to fix it.
- An empty list says why: the sync's problem, "Getting your mail…", or "Nothing in Inbox".

### 6. Later
- Revisit gpui-component, once it targets the same GPUI release, for richer widgets.
