//! A bordered card, and the row that lays out its contents.

use gpui::{Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px};

use crate::theme::Theme;

pub(crate) fn card(theme: &Theme) -> Div {
    div()
        .w(px(420.))
        .flex()
        .flex_col()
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
    let text = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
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
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(leading)
        .child(text)
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .child(trailing),
        )
}
