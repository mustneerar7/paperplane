# Step 06 — Counter and root views

## What
- `RootView`, the window content.
- `CounterView`, the number with its two buttons.

## Why
- Two views on one store show the live store pattern working.

## What we want
- A centred "Hello, world" heading, the counter below it, and − and + buttons.
- While the first load runs, the counter area shows "…", and on failure it shows the error text.

## Algorithm

### 1. CounterView fields
- `store: Entity<AppStore>` is taken from `AppStore::global(cx)`.
- `focus_handle: FocusHandle` is created with `cx.focus_handle()`.
- `_subscriptions: Vec<Subscription>` keeps the observers alive.

### 2. CounterView constructor
- Call `cx.observe(&store, |_, _, cx| cx.notify())` and keep the subscription.

### 3. CounterView render
- Read `self.store.read(cx).counter` and match on `Loadable`.
- Render a large number centred in the view.
- Render a row with a − button and a + button, each a `div().id(...)` with `on_click`.
- The click handlers call `store.update(cx, |s, cx| s.decrement(cx))` and the increment equivalent.
- Set `key_context("Counter")`, `track_focus` and `on_action` for keyboard input.

### 4. Focusable
- Implement `Focusable` for `CounterView` so actions dispatch to it.

### 5. RootView
- Hold an `Entity<CounterView>` created in `RootView::new`.
- Render a full-size flex column on the theme background, with the heading and the counter view.
- Subscribe to `StoreEvent::Error` and show the latest error in a muted line at the bottom.

### 6. Styling
- Take every colour from `Theme::get(cx)`.
- Use hover backgrounds on the buttons and a pointer cursor.
