use gpui::prelude::FluentBuilder;
use gpui::{
    Div, FontWeight, InteractiveElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, px,
};

use crate::theme::Theme;
use crate::views::components::{IconName, icon};
use crate::views::layout::h_flex;

pub(crate) fn nav_item(
    id: impl Into<SharedString>,
    icon_name: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let selector = id.to_string();
    let color = if selected {
        theme.text
    } else {
        theme.text_muted
    };
    let (hover, pressed) = (theme.surface, theme.surface_hover);
    h_flex()
        .id(id)
        .debug_selector(|| selector)
        .gap_2p5()
        .px_2p5()
        .py_1p5()
        .rounded(px(6.))
        .text_sm()
        .text_color(color)
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(pressed))
        .when(selected, |this| {
            this.bg(theme.surface).font_weight(FontWeight::MEDIUM)
        })
        .child(icon(icon_name, px(18.), color))
        .child(label.into())
}
