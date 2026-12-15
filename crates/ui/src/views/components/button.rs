//! A labelled button that tests can find by its id.

use gpui::{Div, InteractiveElement, ParentElement, SharedString, Stateful, Styled, div, px};

use crate::theme::Theme;

pub(crate) fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(|| selector)
        .px_3()
        .py_1()
        .rounded(px(4.))
        .bg(theme.surface)
        .child(label.into())
}
