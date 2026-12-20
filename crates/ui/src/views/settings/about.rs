//! The About page of Settings: what the app is, and which build this is.

use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, Styled, div, px};

use crate::theme::Theme;
use crate::views::components::{IconName, heading, icon};
use crate::views::layout::v_flex;

/// Set by build.rs when the app is built: it ends with the number of commits by then.
const VERSION: &str = env!("PAPERPLANE_VERSION");

pub(super) fn page(theme: &Theme) -> AnyElement {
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
                .child(format!("Version {VERSION}")),
        )
        .child(
            div()
                .pt_1()
                .text_color(theme.text_muted)
                .child("Made with intention for human experience."),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_ends_with_the_number_of_commits() {
        let numbers = |version: &str| -> Vec<u32> {
            version.split('.').map(|n| n.parse().unwrap()).collect()
        };
        let (shown, cargo) = (numbers(VERSION), numbers(env!("CARGO_PKG_VERSION")));
        assert_eq!(shown.len(), 3, "{VERSION}");
        assert_eq!(shown[..2], cargo[..2]);
    }
}
