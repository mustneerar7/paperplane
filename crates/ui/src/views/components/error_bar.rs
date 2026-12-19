use gpui::{Div, InteractiveElement, ParentElement, SharedString, Styled, div, px};

use super::{Button, ButtonSize, ButtonVariant, IconName, icon};
use crate::theme::Theme;
use crate::views::layout::h_flex;

/// Says what went wrong, with a button that does something about it, such as trying again. The
/// caller gives `action` its id, label and what it does, and this its look.
pub(crate) fn error_bar(
    selector: &'static str,
    message: impl Into<SharedString>,
    action: Option<Button>,
    theme: &Theme,
) -> Div {
    h_flex()
        .debug_selector(|| selector.to_owned())
        .flex_none()
        .mx_4()
        .mb_2()
        .pl_3()
        .pr_1p5()
        .py_1p5()
        .gap_2()
        .rounded(px(8.))
        .bg(theme.danger.opacity(0.1))
        .text_color(theme.danger)
        .child(icon(IconName::Warning, px(16.), theme.danger))
        .child(div().flex_1().min_w_0().child(message.into()))
        .children(action.map(|action| {
            action
                .variant(ButtonVariant::Destructive)
                .size(ButtonSize::Small)
        }))
}
