# Step 07 — Actions and key bindings

## What
- Named GPUI actions for every user command, bound to keys and menus.

## Why
- Actions decouple "what to do" from "how it was triggered", which is GPUI's standard pattern.
- The same action later serves buttons, shortcuts, menus and a command palette.

## What we want
- The up and down arrows, plus `cmd-=` and `cmd--`, change the counter when the window is focused.
- `cmd-q` quits from anywhere.

## Algorithm

### 1. Declare actions
- Write `actions!(paperplane, [Increment, Decrement, Quit])` in `actions.rs`.

### 2. Bind keys in `init`
- Call `cx.bind_keys([...])`.
- Bind `KeyBinding::new("up", Increment, Some("Counter"))`.
- Bind `KeyBinding::new("down", Decrement, Some("Counter"))`.
- Bind `cmd-=` and `cmd--` to the same actions, in the same `Counter` context.
- Bind `KeyBinding::new("cmd-q", Quit, None)`.

### 3. View-level handlers
- `CounterView` registers `.on_action(cx.listener(Self::on_increment))`.
- `CounterView` registers `.on_action(cx.listener(Self::on_decrement))`.
- Each handler forwards to the store, so buttons and keys share one code path.

### 4. App-level handler
- Call `cx.on_action(|_: &Quit, cx| cx.quit())` in `init`.

### 5. Focus
- Focus the counter view when the window opens, so its key context is active.
