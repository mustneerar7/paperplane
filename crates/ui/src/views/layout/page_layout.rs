use gpui::{AnyElement, App, Div, ParentElement, SharedString, Styled, Window};

use crate::views::components::app_bar;
use crate::views::layout::v_flex;

/// A page: its app bar, which ends in `trailing`, with `body` filling the rest.
pub(crate) fn page_layout(
    title: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    body: Div,
    window: &Window,
    cx: &App,
) -> Div {
    v_flex()
        .size_full()
        .child(app_bar(title, trailing, window, cx))
        .child(body.flex_1().min_h_0())
}
