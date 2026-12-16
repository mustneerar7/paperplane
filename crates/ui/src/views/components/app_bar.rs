use gpui::{AnyElement, Div, ParentElement, SharedString, Styled};

use crate::theme::Theme;
use crate::views::components::heading;
use crate::views::layout::h_flex;
use crate::window::{TITLE_BAR_HEIGHT, moves_window};

/// The bar across the top of a page, with its title, and `trailing` at the far end.
pub(crate) fn app_bar(
    title: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    theme: &Theme,
) -> Div {
    moves_window(h_flex())
        .flex_none()
        .w_full()
        .h(TITLE_BAR_HEIGHT)
        .px_8()
        .gap_4()
        .border_b_1()
        .border_color(theme.divider)
        .child(heading(title).flex_1().text_lg().min_w_0().truncate())
        .children(trailing)
}
