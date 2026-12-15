use gpui::{IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px};

use crate::actions::ToggleTheme;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, IconName, nav_item};
use crate::views::layout::{h_flex, v_flex};
use crate::views::navigation::Page;

fn theme_toggle(theme: &Theme) -> Button {
    let icon = if theme.is_dark {
        IconName::Sun
    } else {
        IconName::Moon
    };
    Button::new("toggle-theme")
        .icon(icon)
        .variant(ButtonVariant::Ghost)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx))
}

pub(crate) fn sidebar(current: Page, theme: &Theme) -> impl IntoElement {
    let item = |page: Page| {
        nav_item(
            page.nav_id(),
            page.icon(),
            page.label(),
            page == current,
            theme,
        )
        .on_click(move |_, window, cx| window.dispatch_action(page.action(), cx))
    };
    v_flex()
        .w(px(220.))
        .h_full()
        .flex_shrink_0()
        .p_3()
        .pt(px(52.))
        .gap_0p5()
        .children(Page::MAILBOXES.map(item))
        .child(div().flex_1())
        .child(
            h_flex()
                .gap_1()
                .child(item(Page::Accounts).flex_1())
                .child(theme_toggle(theme)),
        )
}
