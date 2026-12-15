use gpui::{
    App, AppContext, Bounds, Context, IntoElement, ParentElement, Render, Styled, TaskExt as _,
    Window, WindowBounds, WindowOptions, px, size,
};

use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{IconName, icon};
use crate::views::layout::v_flex;
use crate::window::{report_focus, titlebar};

pub(crate) struct ComposeView;

impl ComposeView {
    pub(crate) fn open(cx: &mut App) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(720.), px(560.)),
                cx,
            ))),
            window_min_size: Some(size(px(480.), px(360.))),
            titlebar: Some(titlebar("New Message")),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                report_focus(window, cx);
                Self
            })
        })
        .detach_and_log_err(cx);
    }
}

impl Render for ComposeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_1p5()
            .bg(theme.background)
            .font_family(BODY_FONT)
            .text_sm()
            .text_color(theme.text_muted)
            .child(icon(IconName::NotePencil, px(16.), theme.text_muted))
            .child("Compose")
    }
}
