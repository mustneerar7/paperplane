use gpui::{Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px};

use crate::theme::Theme;
use crate::views::layout::{h_flex, v_flex};

pub(crate) fn card(theme: &Theme) -> Div {
    v_flex()
        .w(px(420.))
        .rounded(px(12.))
        .border_1()
        .border_color(theme.surface)
}

pub(crate) fn card_row(
    leading: impl IntoElement,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    trailing: impl IntoElement,
    theme: &Theme,
) -> Div {
    let text = v_flex()
        .flex_1()
        .min_w(px(0.))
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(title.into()),
        )
        .children(subtitle.map(|subtitle| {
            div()
                .truncate()
                .text_sm()
                .text_color(theme.text_muted)
                .child(subtitle)
        }));
    h_flex()
        .gap_3()
        .px_4()
        .py_3()
        .child(leading)
        .child(text)
        .child(h_flex().flex_shrink_0().gap_2().child(trailing))
}
