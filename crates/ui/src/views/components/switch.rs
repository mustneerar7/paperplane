use gpui::prelude::FluentBuilder;
use gpui::{Div, InteractiveElement, ParentElement, SharedString, Stateful, Styled, div, px};

use crate::theme::Theme;
use crate::views::layout::h_flex;

/// Shows whether something is on. What a click does is up to the caller.
pub(crate) fn switch(id: impl Into<SharedString>, on: bool, theme: &Theme) -> Stateful<Div> {
    let id: SharedString = id.into();
    let selector = id.to_string();
    let (track, knob) = if on {
        (theme.accent, theme.on_accent)
    } else {
        (theme.surface_active, theme.background)
    };
    h_flex()
        .id(id)
        .debug_selector(|| selector)
        .flex_none()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .bg(track)
        .when(on, |this| this.justify_end())
        .child(div().size(px(16.)).rounded_full().bg(knob))
}
