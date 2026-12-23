# Step 01 — Title bar

## What
- Minimize, maximize and close buttons that we draw ourselves, and a bar that moves the window.

## Why
- `titlebar` in `window.rs` hides the system's title bar, and GPUI draws no buttons in its place on Windows.
- `start_window_move` and `titlebar_double_click` do nothing on Windows.

## What we want
- The buttons look and work as in other Windows apps, Snap Layouts included.
- They are there in every window and every state, even while the accounts are loading.
- Nothing in our own bars lies under them.

## Algorithm

### 1. The buttons
- Add `views/components/window_controls.rs`, with minimize, maximize and close from left to right.
- Make each 46 px wide and as tall as `TITLE_BAR_HEIGHT`, so their icons line up with ours.
- Show "restore" instead of "maximize" while `window.is_maximized()`.
- Light up the one under the pointer with `theme.surface_hover`, and close with red and a white icon.
- Draw the icons in `theme.text_muted` while the window is not active.
- Add four SVG icons with thin lines, instead of using a Windows font that differs between versions 10 and 11.

### 2. What they do
- Mark them with `window_control_area` as `Min`, `Max` and `Close`, and add no `on_click`.
- GPUI then tells Windows what lies under the pointer, and does the work when the button is released.
- Snap Layouts need this too, since Windows 11 shows them over an area marked `Max`.
- Closing goes through `on_window_should_close`, so the compose window still saves its draft.
- Give each `.occlude()`, or the bar behind it is found first and a click moves the window.

### 3. Where they are drawn
- Draw them once per window, as the last child of its root view, at the top right and over the page.
- Do this in `RootView`, `ComposeView`, `ThreadView` and `SettingsView`, and not in the send-off's window.
- Drawing them in each bar instead would lose them on pages without one, such as while loading.
- Draw nothing on other systems, and nothing in full screen.

### 4. Room for them
- Add `controls_width(window, cx)` to `window.rs`: 138 px on Windows, and 0 elsewhere or in full screen.
- Leave that much free at the right of `app_bar`, the compose window's bar and `CollapsingTitle`.
- In `CollapsingTitle`, use `MARGIN` instead of `BESIDE_BUTTONS` at the left on Windows.
- The tabs in Settings are centred and clear the buttons at the smallest width, so leave them.

### 5. Moving the window
- In `moves_window`, on Windows, mark the bar with `window_control_area(Drag)` and add no mouse handler.
- Windows then moves it, snaps it at the edges, and maximizes it on a double click.
- Everything that can be clicked on a bar needs `.occlude()`, or Windows takes the click for a move.
- Today's buttons, tabs and menus on the bars already have it, so say this in the comment on `moves_window`.
- Keep the handlers as they are for other systems.
