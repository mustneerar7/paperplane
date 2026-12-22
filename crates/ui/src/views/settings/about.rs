//! The About page of Settings: what the app is, and which build this is.

use gpui::{AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, div, px};

use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{IconName, heading, icon};
use crate::views::layout::v_flex;

pub(super) fn page(theme: &Theme, cx: &App) -> AnyElement {
    let store = AppStore::global(cx).read(cx);
    v_flex()
        .size_full()
        // Sits a little above the middle, where the eye takes the middle to be.
        .pb_16()
        .items_center()
        .justify_center()
        .text_center()
        .child(icon(IconName::PaperPlaneTilt, px(48.), theme.text))
        .child(heading("Paperplane").pt_4().text_2xl())
        .child(
            div()
                .debug_selector(|| "build".to_owned())
                .pt_2()
                .child(format!("Version {}", store.version())),
        )
        .child(
            div()
                .pt_1()
                .text_color(theme.text_muted)
                .child("Made with intention for human experience."),
        )
        .into_any_element()
}
