use gpui::{Div, FontWeight, ParentElement, SharedString, Styled, div};

use crate::theme::HEADING_FONT;

pub(crate) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(HEADING_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_2xl()
        .child(text.into())
}
