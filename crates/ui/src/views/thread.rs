//! A window with the messages of one thread, as plain text.

use std::collections::HashMap;

use gpui::{
    App, AppContext, Bounds, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, TaskExt as _, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use paperplane_core::{CoreResult, MessageBody, MessageHeader, MessageId, Thread, ThreadId};

use crate::bridge;
use crate::store::{AppStore, Loadable};
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::heading;
use crate::views::layout::v_flex;
use crate::window::{report_focus, titlebar};

pub(crate) struct ThreadView {
    id: ThreadId,
    subject: SharedString,
    store: Entity<AppStore>,
    thread: Loadable<Thread>,
    bodies: HashMap<MessageId, Loadable<SharedString>>,
}

impl ThreadView {
    /// Opens a window for the thread, or brings forward the one it already has.
    pub(crate) fn open(id: ThreadId, subject: &str, cx: &mut App) {
        let open = cx
            .windows()
            .into_iter()
            .filter_map(|window| window.downcast::<Self>())
            .find(|window| window.read(cx).is_ok_and(|view| view.id == id));
        if let Some(window) = open {
            let _ = window.update(cx, |_, window, _| window.activate_window());
            return;
        }

        let subject = subject_label(subject);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(720.), px(640.)),
                cx,
            ))),
            window_min_size: Some(size(px(480.), px(360.))),
            titlebar: Some(titlebar(subject.clone())),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| Self::new(id, subject, window, cx))
        })
        .detach_and_log_err(cx);
    }

    fn new(
        id: ThreadId,
        subject: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        report_focus(window, cx);
        let store = AppStore::global(cx);
        let thread = store.read(cx).thread(id);
        bridge::run_core_with(cx, thread, Self::apply_thread).detach();
        Self {
            id,
            subject,
            store,
            thread: Loadable::Loading,
            bodies: HashMap::new(),
        }
    }

    fn apply_thread(&mut self, result: CoreResult<Option<Thread>>, cx: &mut Context<Self>) {
        self.thread = match result {
            Ok(Some(thread)) => {
                for message in &thread.messages {
                    let id = message.id;
                    let store = self.store.read(cx);
                    let body = store.message_body(thread.account, message.remote_id.clone());
                    bridge::run_core_with(cx, body, move |view: &mut Self, result, cx| {
                        view.apply_body(id, result, cx);
                    })
                    .detach();
                }
                Loadable::Ready(thread)
            }
            Ok(None) => Loadable::Failed("This conversation no longer exists.".to_owned()),
            Err(e) => Loadable::Failed(e.user_message().to_owned()),
        };
        cx.notify();
    }

    fn apply_body(
        &mut self,
        id: MessageId,
        result: CoreResult<MessageBody>,
        cx: &mut Context<Self>,
    ) {
        let body = match result {
            Ok(body) => Loadable::Ready(body.text.into()),
            Err(error) => {
                tracing::warn!(message = id.get(), %error, "could not load a message body");
                Loadable::Failed(error.user_message().to_owned())
            }
        };
        self.bodies.insert(id, body);
        cx.notify();
    }

    fn message(&self, message: &MessageHeader, theme: &Theme) -> Div {
        let (text, color) = match self.bodies.get(&message.id) {
            Some(Loadable::Ready(text)) if text.is_empty() => {
                ("This message has no text.".into(), theme.text_muted)
            }
            Some(Loadable::Ready(text)) => (text.clone(), theme.text),
            Some(Loadable::Failed(error)) => (error.clone().into(), theme.danger),
            Some(Loadable::Loading) | None => ("Loading…".into(), theme.text_muted),
        };
        v_flex()
            .w_full()
            .px_8()
            .py_5()
            .gap_4()
            .border_t_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(message.from_addr.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(format!("To {}", message.to_addrs)),
                    ),
            )
            .child(div().w_full().text_sm().text_color(color).child(text))
    }
}

pub(crate) fn subject_label(subject: &str) -> SharedString {
    if subject.trim().is_empty() {
        return "(no subject)".into();
    }
    subject.to_owned().into()
}

impl Render for ThreadView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let content = div().id("messages").flex_1().min_h_0().overflow_y_scroll();
        let content = match &self.thread {
            Loadable::Ready(thread) => {
                content.children(thread.messages.iter().map(|m| self.message(m, &theme)))
            }
            Loadable::Loading => content,
            Loadable::Failed(message) => content.child(
                div()
                    .px_8()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(message.clone()),
            ),
        };
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(BODY_FONT)
            .child(
                // The top padding clears the window's close buttons.
                div()
                    .px_8()
                    .pt(px(52.))
                    .pb_5()
                    .child(heading(self.subject.clone()).line_clamp(2).text_ellipsis()),
            )
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle};
    use paperplane_core::CoreError;

    use super::*;
    use crate::test_support::{core_with_mail, start, wait_for_inbox};
    use crate::views::RootView;

    fn thread_windows(cx: &mut VisualTestContext) -> Vec<WindowHandle<ThreadView>> {
        let windows = cx.update(|_, cx| cx.windows());
        windows.into_iter().filter_map(|w| w.downcast()).collect()
    }

    fn bodies(view: &ThreadView) -> Vec<Loadable<SharedString>> {
        let Loadable::Ready(thread) = &view.thread else {
            return vec![];
        };
        let body = |m: &MessageHeader| view.bodies.get(&m.id).cloned();
        thread.messages.iter().filter_map(body).collect()
    }

    #[gpui::test]
    async fn clicking_a_thread_shows_its_messages_in_one_new_window(cx: &mut TestAppContext) {
        let (core, provider) = core_with_mail(&[("m1", "t1", "Hello"), ("m2", "t1", "Again")]);
        // m2 was deleted at Gmail after the sync stored its header.
        provider.set_body(
            "m1",
            MessageBody {
                text: "Dear Ada".to_owned(),
                ..MessageBody::default()
            },
        );
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_inbox(cx, &store, 1).await;
        cx.run_until_parked();

        for _ in 0..2 {
            let row = cx.debug_bounds("thread-1").unwrap();
            cx.simulate_click(row.center(), Modifiers::none());
            cx.run_until_parked();
        }
        let windows = thread_windows(cx);
        assert_eq!(windows.len(), 1);

        let view = windows[0].root(cx).unwrap();
        cx.condition(&view, |view, _| bodies(view).len() == 2).await;
        view.read_with(cx, |view, _| {
            assert_eq!(view.subject, "Hello");
            let gone = CoreError::NotFound("message").user_message().to_owned();
            assert_eq!(
                bodies(view),
                [Loadable::Ready("Dear Ada".into()), Loadable::Failed(gone)]
            );
        });
    }
}
