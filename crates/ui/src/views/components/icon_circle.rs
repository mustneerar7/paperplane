use gpui::{Div, FontWeight, ParentElement, Pixels, Styled};

use crate::theme::Theme;
use crate::views::layout::h_flex;

pub(crate) fn icon_circle(glyph: &'static str, size: Pixels, theme: &Theme) -> Div {
    h_flex()
        .size(size)
        .flex_shrink_0()
        .rounded_full()
        .bg(theme.surface)
        .justify_center()
        .text_color(theme.text_muted)
        .text_size(size * 0.45)
        .font_weight(FontWeight::MEDIUM)
        .child(glyph)
}
