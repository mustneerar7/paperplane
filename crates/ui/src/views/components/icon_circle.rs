//! A glyph centred in a filled circle.

use gpui::{Div, FontWeight, ParentElement, Pixels, Styled, div};

use crate::theme::Theme;

pub(crate) fn icon_circle(glyph: &'static str, size: Pixels, theme: &Theme) -> Div {
    div()
        .size(size)
        .flex_shrink_0()
        .rounded_full()
        .bg(theme.surface)
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.text_muted)
        .text_size(size * 0.45)
        .font_weight(FontWeight::MEDIUM)
        .child(glyph)
}
