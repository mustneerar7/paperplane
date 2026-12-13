# Step 11 — Login UI

## What
- A sign-in panel in the window, driven by new fields in the app store.

## Why
- Login is long-running and can fail in several ways, so the UI needs clear states.

## What we want
- With no accounts, the window offers "Sign in with Google", and afterwards it lists the signed-in email.

## Algorithm

### 1. Store fields
- `accounts: Loadable<Vec<Account>>` holds the account list.
- `login: LoginState` is `Idle`, `WaitingForBrowser`, `Finishing` or `Failed(String)`.
- `_login_task: Option<Task<()>>` holds the running login, and dropping it cancels.

### 2. Store commands
- `start_gmail_login(cx)` calls core and receives the URL and task.
- It then calls `cx.open_url(&url)` and sets `WaitingForBrowser`.
- It awaits the task in `cx.spawn` and applies the result.
- `cancel_login(cx)` drops `_login_task` and sets `Idle`.
- `sign_out(account_id, cx)` calls core and waits for `AccountsChanged`.

### 3. Events
- On `AccountsChanged`, reload `accounts` from core.
- On `AccountStatusChanged`, update that one account in place.

### 4. View
- Add `AccountsView`, which observes the store like `CounterView` does.
- `Idle` with no accounts shows the sign-in button.
- `WaitingForBrowser` shows "Continue in your browser…" and a Cancel button.
- `Failed` shows the message and a Try again button.
- Each account shows its email, a status dot and Sign out.
- `NeedsReauth` shows a "Sign in again" button.

### 5. No config
- If core reports `ProviderNotConfigured`, show where to put `google-client.toml`.

### 6. Actions
- Add the `SignIn`, `CancelSignIn` and `SignOut` actions.
