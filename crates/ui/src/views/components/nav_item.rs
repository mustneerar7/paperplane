use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Stateful, StatefulInteractiveElement, Styled, div, px,
};

use crate::theme::Theme;
use crate::views::components::{AnimatedIcon, IconName, icon};
use crate::views::layout::h_flex;

/// What goes before a navigation item's name: an icon, or a dot in the item's own color, such
/// as a label's. A dot with no color takes the text's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum NavIcon {
    Icon(IconName),
    Dot(Option<Hsla>),
}

impl From<IconName> for NavIcon {
    fn from(name: IconName) -> Self {
        Self::Icon(name)
    }
}

impl NavIcon {
    pub(crate) fn render(self, size: Pixels, color: Hsla) -> AnyElement {
        match self {
            Self::Icon(name) => icon(name, size, color).into_any_element(),
            // Takes the icon's room, so names line up whichever an item has.
            Self::Dot(dot) => div()
                .flex_none()
                .size(size)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(size * 0.45)
                        .rounded_full()
                        .bg(dot.unwrap_or(color)),
                )
                .into_any_element(),
        }
    }
}

/// The group of an item and the button that takes the place of its count while the pointer is
/// on either.
pub(crate) const ITEM_WITH_BUTTON: &str = "item-with-button";

pub(crate) fn nav_item(
    id: impl Into<SharedString>,
    icon_name: impl Into<NavIcon>,
    label: impl Into<SharedString>,
    unread: i64,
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
    let icon = match icon_name.into() {
        NavIcon::Icon(name) => AnimatedIcon::new("icon", name, px(16.), color)
            .selected(selected)
            .into_any_element(),
        dot => dot.render(px(16.), color),
    };
    let (hover, pressed) = (theme.surface, theme.surface_hover);
    h_flex()
        .id(id)
        .debug_selector(|| selector)
        .gap_2()
        .px_2p5()
        .py_1()
        .rounded(px(6.))
        .text_size(px(13.))
        .text_color(color)
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(pressed))
        .when(selected, |this| {
            this.bg(theme.surface).font_weight(FontWeight::MEDIUM)
        })
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .when(unread > 0, |this| {
            this.child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .group_hover(ITEM_WITH_BUTTON, |style| style.invisible())
                    .child(unread.to_string()),
            )
        })
}
