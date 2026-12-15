use gpui::{Div, Styled, div};

pub(crate) fn v_flex() -> Div {
    div().flex().flex_col()
}

pub(crate) fn h_flex() -> Div {
    div().flex().flex_row().items_center()
}
