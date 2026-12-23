use gpui::{AnyElement, App, Div, ParentElement, SharedString, Styled, Window, px};

use crate::theme::Theme;
use crate::views::components::heading;
use crate::views::layout::h_flex;
use crate::window::{TITLE_BAR_HEIGHT, controls_width, moves_window};

/// The bar across the top of a page, with its title, and `trailing` at the far end.
pub(crate) fn app_bar(
    title: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Div {
    moves_window(h_flex(), cx)
        .flex_none()
        .w_full()
        .h(TITLE_BAR_HEIGHT)
        .pl_8()
        .pr(px(32.) + controls_width(window, cx))
        .gap_4()
        .border_b_1()
        .border_color(Theme::get(cx).divider)
        .child(heading(title).flex_1().min_w_0().truncate())
        .children(trailing)
}
