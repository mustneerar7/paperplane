use gpui::{AnyElement, Div, ParentElement, SharedString, Styled};

use crate::theme::Theme;
use crate::views::components::app_bar;
use crate::views::layout::v_flex;

/// A page: its app bar, which ends in `trailing`, with `body` filling the rest.
pub(crate) fn page_layout(
    title: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    body: Div,
    theme: &Theme,
) -> Div {
    v_flex()
        .size_full()
        .child(app_bar(title, trailing, theme))
        .child(body.flex_1().min_h_0())
}
