# Step 04 — Global access

## What
- A `Global` newtype that makes the store entity reachable from anywhere in the app.

## Why
- Zed exposes shared entities this way, so views never have to pass the store down by hand.
- The global holds a handle and the entity holds the state, so observers keep working.

## What we want
- `AppStore::global(cx)` returns the one `Entity<AppStore>` from any context.

## Algorithm

### 1. Newtype
- Declare `struct GlobalAppStore(Entity<AppStore>)`.
- Implement `gpui::Global` for it.

### 2. Create once
- `AppStore::init(core, cx: &mut App)` creates the entity with `cx.new(...)`.
- Inside the constructor, subscribe to core events, as described in the core bridge step.
- Inside the constructor, start the first counter load.
- Install the handle with `cx.set_global(GlobalAppStore(entity))`.

### 3. Access
- `AppStore::global(cx: &App) -> Entity<AppStore>` clones the handle out of the global.
- Access before `init` is a programming error, and the panic message should say so.

### 4. Why not store the struct in the global directly
- `observe_global` re-runs on any write to the global, which is too coarse.
- A plain struct in a global also cannot emit typed events.
- Wrapping an entity gives both `observe` and `subscribe`.
