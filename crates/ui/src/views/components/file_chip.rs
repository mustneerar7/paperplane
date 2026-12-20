use gpui::{
    Div, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful, Styled,
    div, px,
};

use super::{IconName, icon};
use crate::file_size::format_size;
use crate::theme::Theme;
use crate::views::layout::h_flex;

pub(crate) const CHIP_HEIGHT: f32 = 28.;

/// A file on a message. `end` goes after its name and size; the caller adds what a click does.
pub(crate) fn file_chip(
    id: impl Into<ElementId>,
    name: SharedString,
    size: Option<u64>,
    selected: bool,
    end: impl IntoElement,
    theme: &Theme,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .max_w_full()
        .h(px(CHIP_HEIGHT))
        .pl_2()
        .pr(px(1.))
        .gap_1p5()
        .rounded(px(8.))
        .border_1()
        .border_color(if selected {
            theme.accent
        } else {
            theme.surface
        })
        .bg(theme.surface)
        .text_size(px(13.))
        .child(icon(IconName::File, px(16.), theme.text_muted))
        .child(
            div()
                .min_w_0()
                .max_w(px(220.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .child(name),
        )
        .children(size.map(|size| {
            div()
                .flex_none()
                .text_color(theme.text_muted)
                .child(format!("· {}", format_size(size)))
        }))
        .child(end)
}
