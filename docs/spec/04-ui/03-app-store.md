# Step 03 — App store entity

## What
- `AppStore`, the plain struct that holds the UI's live copy of core data.

## Why
- Views should not each call core or keep their own copies of shared data.
- One store entity means one place that notifies every view.

## What we want
- `AppStore` holds the counter and its loading state, and changes only through its methods.

## Algorithm

### 1. Fields
- `core: Core` is the handle used for every call into core.
- `counter: Loadable<i64>` is `Loading`, `Ready(i64)` or `Failed(String)`.
- `_events: Task<()>` holds the core event pump, which is cancelled when the store drops.

### 2. Events
- `StoreEvent` has `Error(String)` for now.
- Implement `EventEmitter<StoreEvent>` for `AppStore`.

### 3. Read methods
- `counter(&self) -> Option<i64>` returns the value only when it is ready.

### 4. Command methods
- `increment(&mut self, cx: &mut Context<Self>)` calls core through the bridge.
- `decrement(&mut self, cx: &mut Context<Self>)` calls core through the bridge.
- Each command sends the request and leaves state unchanged until core answers.

### 5. Apply methods
- `apply_counter(&mut self, value, cx)` sets `Ready(value)` and calls `cx.notify()`.
- `apply_error(&mut self, err, cx)` emits `StoreEvent::Error` and logs it.

### 6. Rule
- Only `apply_*` methods change fields, which keeps every state change easy to find.
