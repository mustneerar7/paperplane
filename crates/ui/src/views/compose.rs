use gpui::{
    App, AppContext, Bounds, Context, Entity, Focusable, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, TaskExt as _, Window, WindowBounds, WindowOptions, div, px,
    size,
};

use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{RichEditor, TextInput, TextInputEvent};
use crate::views::layout::{h_flex, v_flex};
use crate::window::{TITLE_BAR_HEIGHT, report_focus, titlebar};

const UNTITLED: &str = "New Message";

pub(crate) struct ComposeView {
    to: Entity<TextInput>,
    subject: Entity<TextInput>,
    body: Entity<RichEditor>,
    _subscriptions: Vec<Subscription>,
}

impl ComposeView {
    pub(crate) fn open(cx: &mut App) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(720.), px(560.)),
                cx,
            ))),
            window_min_size: Some(size(px(480.), px(360.))),
            titlebar: Some(titlebar(UNTITLED)),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                report_focus(window, cx);
                Self::new(window, cx)
            })
        })
        .detach_and_log_err(cx);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let to = cx.new(|cx| TextInput::new(window, cx).placeholder("Name or email"));
        let subject = cx.new(|cx| TextInput::new(window, cx));
        let body = cx.new(|cx| RichEditor::new(window, cx));
        let subscriptions =
            vec![
                cx.subscribe_in(&subject, window, |_, subject, event, window, cx| {
                    if *event == TextInputEvent::Changed {
                        let title = subject.read(cx).text().trim();
                        window.set_window_title(if title.is_empty() { UNTITLED } else { title });
                    }
                }),
            ];
        window.focus(&to.read(cx).focus_handle(cx), cx);
        Self {
            to,
            subject,
            body,
            _subscriptions: subscriptions,
        }
    }
}

fn field(label: &'static str, input: Entity<TextInput>, theme: &Theme) -> impl IntoElement {
    h_flex()
        .h(px(32.))
        .px_4()
        .gap_3()
        .border_b_1()
        .border_color(theme.divider)
        .child(
            div()
                .w(px(56.))
                .text_color(theme.text_muted)
                .child(SharedString::from(label)),
        )
        .child(div().flex_1().min_w_0().child(input))
}

impl Render for ComposeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        v_flex()
            .size_full()
            .pt(TITLE_BAR_HEIGHT)
            .bg(theme.background)
            .font_family(BODY_FONT)
            .text_sm()
            .text_color(theme.text)
            .child(field("To", self.to.clone(), theme))
            .child(field("Subject", self.subject.clone(), theme))
            .child(div().flex_1().min_h_0().pt_2().child(self.body.clone()))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::test_support::{memory_core, start};

    fn open(cx: &mut TestAppContext) -> (Entity<ComposeView>, &mut VisualTestContext) {
        start(cx, memory_core());
        cx.update(ComposeView::open);
        cx.run_until_parked();
        let window = cx
            .update(|cx| cx.windows().last().copied())
            .and_then(|window| window.downcast::<ComposeView>())
            .unwrap();
        let view = window.root(cx).unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (view, cx)
    }

    #[gpui::test]
    async fn typing_starts_in_the_to_field(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        cx.simulate_input("ana@example.com");
        let to = view.read_with(cx, |view, cx| view.to.read(cx).text().to_owned());
        assert_eq!(to, "ana@example.com");
    }

    #[gpui::test]
    async fn the_window_title_follows_the_subject(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let subject = view.read_with(cx, |view, _| view.subject.clone());
        cx.update(|window, cx| window.focus(&subject.focus_handle(cx), cx));
        cx.run_until_parked();
        cx.simulate_input("Launch notes");
        assert_eq!(cx.window_title().as_deref(), Some("Launch notes"));
        cx.simulate_keystrokes("cmd-a backspace");
        assert_eq!(cx.window_title().as_deref(), Some(UNTITLED));
    }

    #[gpui::test]
    async fn the_body_takes_formatted_text(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let body = view.read_with(cx, |view, _| view.body.clone());
        cx.update(|window, cx| window.focus(&body.focus_handle(cx), cx));
        cx.run_until_parked();
        cx.simulate_input("## Agenda");
        let doc = body.read_with(cx, |body, _| body.doc().clone());
        assert_eq!(doc.plain_text(), "Agenda");
        assert_eq!(doc.blocks[0].kind, paperplane_core::BlockKind::Heading2);
    }
}
