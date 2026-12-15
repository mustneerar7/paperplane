use gpui::{Div, ParentElement, Styled, px};

use crate::theme::Theme;
use crate::views::components::{IconName, icon};
use crate::views::layout::h_flex;

pub(crate) fn icon_tile(name: IconName, theme: &Theme) -> Div {
    h_flex()
        .size(px(32.))
        .flex_shrink_0()
        .justify_center()
        .rounded(px(8.))
        .bg(theme.surface)
        .child(icon(name, px(16.), theme.text_muted))
}
