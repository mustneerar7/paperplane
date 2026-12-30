use gpui::{AnyElement, App, Div, ParentElement, Pixels, SharedString, Styled, Window, div};

use crate::theme::Theme;
use crate::views::components::heading;
use crate::views::layout::h_flex;
use crate::window::{TITLE_BAR_HEIGHT, controls_width, moves_window};

/// What an app bar shows besides the buttons at its end.
pub(crate) enum BarContent {
    Title(SharedString),
    /// In the middle of the page, and as wide as given where there is room.
    Centered(AnyElement, Pixels),
}

/// The bar across the top of a page, with `content`, and `trailing` at the far end.
pub(crate) fn app_bar(
    content: BarContent,
    trailing: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Div {
    let controls = controls_width(window, cx);
    let bar = moves_window(h_flex(), cx)
        .flex_none()
        .w_full()
        .h(TITLE_BAR_HEIGHT)
        .px_8()
        .gap_4()
        .border_b_1()
        .border_color(Theme::get(cx).divider);
    let end = h_flex().pr(controls).children(trailing);
    match content {
        BarContent::Title(title) => bar
            .child(heading(title).flex_1().min_w_0().truncate())
            .child(end.flex_none()),
        // The sides are equally wide, unless the end needs more than its half.
        BarContent::Centered(content, width) => bar
            .child(div().flex_1().min_w_0())
            .child(div().w(width).min_w_0().child(content))
            // Padding of its own would come on top of its half.
            .child(div().flex_1().child(end.justify_end())),
    }
}
