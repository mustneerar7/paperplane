# Step 04 — Label sync

## What
- Downloading the account's labels before any messages.

## Why
- Messages reference labels by id, so labels must exist first for the links to resolve.

## What we want
- Every Gmail label, system and user, stored with its unread count.

## Algorithm

### 1. List
- Call `labels.list` to get every label id and name.

### 2. Counts
- Call `labels.get` for `INBOX`, `UNREAD` and each user label to read `messagesUnread`.

### 3. Store
- Upsert all labels in one transaction.
- Delete labels that no longer exist remotely.

### 4. Map system labels
- Map `INBOX`, `SENT`, `DRAFT`, `TRASH`, `SPAM`, `STARRED`, `IMPORTANT` and `UNREAD` to fixed kinds.
- Hide `CATEGORY_*` labels from the sidebar for now, while still storing them.

### 5. Announce
- Emit `MailChanged(account)` once the labels are stored.
