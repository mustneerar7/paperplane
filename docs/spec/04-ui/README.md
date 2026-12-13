# Module 04 — UI (`paperplane-ui`)

## What we are building
- A GPUI 0.3 front end that opens one window saying "Hello, world", with a live counter below.
- An app-wide store that holds UI state and mirrors core data, reachable from any view.

## Why
- GPUI's state model is explicit: state lives in `Entity<T>` values owned by the `App`.
- Changes go through `entity.update(cx, ...)` plus `cx.notify()`, and observers re-render.
- One app store set up now becomes the home for accounts, folders and threads later.

## What we want
- Clicking + or −, or pressing the keys, changes the number on screen.
- The new number comes back through core and the database, not from local view state.
- A second view watching the same store would update too, without extra wiring.

## The state pattern (GPUI-recommended)
- The model is `Entity<AppStore>`, a plain struct that GPUI owns.
- The global access point is `GlobalAppStore(Entity<AppStore>)`, which implements `gpui::Global`.
- Views hold the store entity and call `cx.observe(&store, ...)` to re-render when it notifies.
- One-off happenings, such as errors to show, use `EventEmitter<StoreEvent>` and `cx.subscribe`.
- Core events reach the store through one long-lived `cx.spawn` task owned by the store.

## Module layout inside the crate
- `lib.rs` holds `init(cx, core)` and `run(core)`.
- `store.rs` holds `AppStore`, `GlobalAppStore` and `StoreEvent`.
- `bridge.rs` holds the helpers that await core tasks from GPUI.
- `actions.rs` holds the action definitions and key bindings.
- `theme.rs` holds a minimal palette as a `Global`.
- `views/root.rs` holds the window root, and `views/counter.rs` holds the counter.

## Steps
- [01 — Crate skeleton](01-crate-skeleton.md)
- [02 — Theme](02-theme.md)
- [03 — App store entity](03-app-store.md)
- [04 — Global access](04-global-store.md)
- [05 — Core bridge](05-core-bridge.md)
- [06 — Counter and root views](06-views.md)
- [07 — Actions and key bindings](07-actions-and-keys.md)
- [08 — Window, menus and quit](08-window-and-menus.md)
- [09 — Tests](09-tests.md)
