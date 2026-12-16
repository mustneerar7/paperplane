use gpui::{Div, FontWeight, ParentElement, Rems, SharedString, Styled, div, rems};

use crate::theme::HEADING_FONT;

pub(super) const HEADING_SIZE: Rems = rems(1.125);

pub(crate) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(HEADING_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(HEADING_SIZE)
        .child(text.into())
}
