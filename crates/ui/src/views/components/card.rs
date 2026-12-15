use gpui::{Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px};

use crate::theme::Theme;
use crate::views::layout::{h_flex, v_flex};

pub(crate) fn card(theme: &Theme) -> Div {
    v_flex()
        .w(px(440.))
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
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
        .gap_0p5()
        .child(
            div()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(title.into()),
        )
        .children(subtitle.map(|subtitle| {
            div()
                .truncate()
                .text_xs()
                .text_color(theme.text_muted)
                .child(subtitle)
        }));
    h_flex()
        .gap_3()
        .px_4()
        .py_3()
        .child(leading)
        .child(text)
        .child(h_flex().flex_shrink_0().gap_1().child(trailing))
}
