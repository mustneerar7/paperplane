use gpui::{Div, ParentElement, SharedString, Styled};

use crate::views::components::heading;
use crate::views::layout::v_flex;

pub(crate) fn page_layout(title: impl Into<SharedString>) -> Div {
    v_flex()
        .size_full()
        .px_8()
        .py_6()
        .gap_6()
        .child(heading(title))
}
