//! The General page of Settings: how the app looks.

use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, px,
};
use paperplane_core::Appearance;

use super::{option, section};
use crate::actions::{TogglePreviews, ToggleTheme};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Dropdown, IconName, choice, marked_entry, switch};
use crate::views::layout::v_flex;

fn appearance_name(appearance: Appearance) -> &'static str {
    match appearance {
        Appearance::Light => "Light",
        Appearance::Dark => "Dark",
    }
}

/// The menu that picks between the light and the dark look.
pub(super) fn appearance_menu(window: &mut Window, cx: &mut Context<Dropdown>) -> Dropdown {
    Dropdown::new(
        "appearance",
        |cx| {
            let theme = Theme::get(cx);
            choice("appearance", appearance_name(theme.appearance()), theme)
                .text_size(px(13.))
                // Its arrow lines up with the switches below, and only its hover color sticks out.
                .mr(px(-8.))
                .into_any_element()
        },
        px(140.),
        |cx| {
            let theme = *Theme::get(cx);
            let entries = [Appearance::Light, Appearance::Dark].map(|appearance| {
                let name = appearance_name(appearance);
                let selector = format!("appearance-{}", name.to_lowercase());
                let tick = (theme.appearance() == appearance).then_some(IconName::Check);
                marked_entry(selector, tick, name, theme.text_muted, &theme).on_click(cx.listener(
                    move |menu, _, window, cx| {
                        if Theme::get(cx).appearance() != appearance {
                            window.dispatch_action(Box::new(ToggleTheme), cx);
                        }
                        menu.close(window, cx);
                    },
                ))
            });
            v_flex().p_1().children(entries).into_any_element()
        },
        window,
        cx,
    )
    .below_right()
}

pub(super) fn page(appearance: &Entity<Dropdown>, theme: &Theme, cx: &App) -> Vec<AnyElement> {
    let shows_previews = AppStore::global(cx).read(cx).shows_previews();
    let previews = switch("show-previews", shows_previews, theme)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(TogglePreviews), cx));
    let group = |title, row: Div| section(title, theme).child(row);
    vec![
        group(
            "Appearance",
            option(
                "Theme",
                "Light or dark, in every window.",
                appearance.clone(),
                theme,
            ),
        )
        .into_any_element(),
        group(
            "Mail list",
            option(
                "Show preview text",
                "The start of each message, under its subject.",
                previews,
                theme,
            ),
        )
        .into_any_element(),
    ]
}
