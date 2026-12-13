# Step 02 — Theme

## What
- One small palette stored as a GPUI `Global`.

## Why
- Hard-coded colours spread fast, and one struct now keeps later restyling to one file.

## What we want
- Every view reads its colours through `Theme::get(cx)`.

## Algorithm

### 1. Struct
- `Theme` has `background`, `surface`, `surface_hover`, `text`, `text_muted` and `accent`, all as `Hsla`.

### 2. Global
- Implement `gpui::Global` for `Theme`.
- Install it in `init` with `cx.set_global(Theme::dark())`.

### 3. Accessor
- `Theme::get(cx: &App) -> &Theme` returns `cx.global::<Theme>()`.

### 4. Light and dark
- Ship only `Theme::dark()` now.
- Add `Theme::light()` and follow the system appearance later.

### 5. Typography
- Use GPUI's default system font, with sizes from its `text_*` helpers.
