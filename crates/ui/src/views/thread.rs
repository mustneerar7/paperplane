//! A window with the messages of one thread.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Task, TaskExt as _, Window, WindowBounds, WindowOptions, div, px, size,
};
use paperplane_core::{CoreResult, MessageBody, MessageHeader, MessageId, Thread, ThreadId};

use crate::bridge;
use crate::dates;
use crate::html;
use crate::store::{AppStore, Loadable, StoreEvent};
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::heading;
use crate::views::layout::{h_flex, v_flex};
use crate::window::{report_focus, titlebar};

/// What a message says, ready to draw.
#[derive(Debug, Clone, PartialEq)]
enum Body {
    Text(SharedString),
    Html(Rc<html::Document>),
}

pub(crate) struct ThreadView {
    id: ThreadId,
    subject: SharedString,
    store: Entity<AppStore>,
    thread: Loadable<Thread>,
    thread_task: Task<()>,
    bodies: HashMap<MessageId, Loadable<Body>>,
    _subscriptions: Vec<Subscription>,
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
        let changes = cx.subscribe(&store, |this, _, event: &StoreEvent, cx| {
            if *event == StoreEvent::MailChanged {
                this.reload(cx);
            }
        });
        let mut this = Self {
            id,
            subject,
            store,
            thread: Loadable::Loading,
            thread_task: Task::ready(()),
            bodies: HashMap::new(),
            _subscriptions: vec![changes],
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let thread = self.store.read(cx).thread(self.id);
        self.thread_task = bridge::run_core_with(cx, thread, Self::apply_thread);
    }

    fn apply_thread(&mut self, result: CoreResult<Option<Thread>>, cx: &mut Context<Self>) {
        self.thread = match result {
            Ok(Some(thread)) => {
                for message in &thread.messages {
                    let id = message.id;
                    if self.bodies.contains_key(&id) {
                        continue;
                    }
                    self.bodies.insert(id, Loadable::Loading);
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
            Ok(MessageBody {
                text,
                html: Some(html),
                ..
            }) => {
                self.read_html(id, html, text.into(), cx);
                return;
            }
            Ok(body) => Loadable::Ready(Body::Text(body.text.into())),
            Err(error) => {
                tracing::warn!(message = id.get(), %error, "could not load a message body");
                Loadable::Failed(error.user_message().to_owned())
            }
        };
        self.bodies.insert(id, body);
        cx.notify();
    }

    /// Reads the HTML off the main thread, since a newsletter can take longer than a frame.
    fn read_html(&self, id: MessageId, html: String, text: SharedString, cx: &mut Context<Self>) {
        let fonts = cx.text_system().clone();
        let document = cx.background_spawn(async move {
            html::parse(&html, &|text, style| {
                let font = fonts.resolve_font(&html::font(style));
                let width = |c| fonts.layout_width(font, px(style.size()), c);
                text.chars().map(width).sum::<Pixels>().into()
            })
        });
        cx.spawn(async move |view, cx| {
            let body = match document.await {
                Some(document) => Body::Html(Rc::new(document)),
                None => Body::Text(text),
            };
            let _ = view.update(cx, |view, cx| {
                view.bodies.insert(id, Loadable::Ready(body));
                cx.notify();
            });
        })
        .detach();
    }

    fn message(&self, message: &MessageHeader, theme: &Theme, cx: &App) -> Div {
        let plain = |text: SharedString, color| {
            let text = div().w_full().text_sm().text_color(color).child(text);
            text.into_any_element()
        };
        let body = match self.bodies.get(&message.id) {
            Some(Loadable::Ready(Body::Html(document))) => {
                let id = format!("message-{}", message.id.get());
                html::render(document, &id, cx).into_any_element()
            }
            Some(Loadable::Ready(Body::Text(text))) if text.is_empty() => {
                plain("This message has no text.".into(), theme.text_muted)
            }
            Some(Loadable::Ready(Body::Text(text))) => plain(text.clone(), theme.text),
            Some(Loadable::Failed(error)) => plain(error.clone().into(), theme.danger),
            Some(Loadable::Loading) | None => plain("Loading…".into(), theme.text_muted),
        };
        v_flex()
            .w_full()
            .px_8()
            .py_5()
            .gap_4()
            .border_t_1()
            .border_color(theme.divider)
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_4()
                            .items_start()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(message.from_addr.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(dates::full(message.date)),
                            ),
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
            .child(body)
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
                content.children(thread.messages.iter().map(|m| self.message(m, &theme, cx)))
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
    use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle, point};
    use paperplane_core::{CoreError, MailChanges, Timestamp};

    use super::*;
    use crate::test_support::{click, core_with_mail, inbox_message, start, wait_for_threads};
    use crate::views::RootView;

    fn thread_windows(cx: &mut VisualTestContext) -> Vec<WindowHandle<ThreadView>> {
        let windows = cx.update(|_, cx| cx.windows());
        windows.into_iter().filter_map(|w| w.downcast()).collect()
    }

    fn bodies(view: &ThreadView) -> Vec<Loadable<Body>> {
        let Loadable::Ready(thread) = &view.thread else {
            return vec![];
        };
        let body = |m: &MessageHeader| view.bodies.get(&m.id).cloned();
        thread.messages.iter().filter_map(body).collect()
    }

    fn plain(text: &str) -> Loadable<Body> {
        Loadable::Ready(Body::Text(text.to_owned().into()))
    }

    fn body(text: &str) -> MessageBody {
        MessageBody {
            text: text.to_owned(),
            ..MessageBody::default()
        }
    }

    async fn wait_for_bodies(
        cx: &mut VisualTestContext,
        view: &Entity<ThreadView>,
        expected: Vec<Loadable<Body>>,
    ) {
        cx.condition(view, move |view, _| bodies(view) == expected)
            .await;
    }

    #[gpui::test]
    async fn a_thread_opens_in_one_window_that_follows_new_mail(cx: &mut TestAppContext) {
        let messages = vec![
            inbox_message("m1", "t1", "Hello"),
            inbox_message("m2", "t1", "Again"),
        ];
        let (core, provider) = core_with_mail(&["ada@example.com"], messages.clone());
        // m2 was deleted at Gmail after the sync stored its header.
        provider.set_body("m1", body("Dear Ada"));
        provider.set_body("m3", body("One more thing"));
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();

        for _ in 0..2 {
            let row = cx.debug_bounds("thread-1").unwrap();
            cx.simulate_click(row.center(), Modifiers::none());
            cx.run_until_parked();
        }
        let windows = thread_windows(cx);
        assert_eq!(windows.len(), 1);

        let view = windows[0].root(cx).unwrap();
        view.read_with(cx, |view, _| assert_eq!(view.subject, "Hello"));
        let gone = CoreError::NotFound("message").user_message().to_owned();
        let mut expected = vec![plain("Dear Ada"), Loadable::Failed(gone)];
        wait_for_bodies(cx, &view, expected.clone()).await;

        let mut messages = messages;
        messages.push(inbox_message("m3", "t1", "And again"));
        messages[2].date = Timestamp::from_millis(99);
        provider.set_messages(messages);
        provider.expect_changes(Some(MailChanges {
            added: vec!["m3".to_owned()],
            history_id: "101".to_owned(),
            ..MailChanges::default()
        }));
        store.read_with(cx, |store, _| store.refresh());
        expected.push(plain("One more thing"));
        wait_for_bodies(cx, &view, expected).await;
    }

    #[gpui::test]
    async fn html_is_drawn_and_its_links_open_in_the_browser(cx: &mut TestAppContext) {
        let (core, provider) = core_with_mail(
            &["ada@example.com"],
            vec![inbox_message("m1", "t1", "Hello")],
        );
        let html = "<table width='100%'><tr><td><a href='https://a.example/1'>Text link</a></td>\
            </tr></table><a href='https://a.example/2' style='padding:9px;background:#000'>Go</a>";
        provider.set_body(
            "m1",
            MessageBody {
                html: Some(html.to_owned()),
                ..body("Plain")
            },
        );
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        click(cx, "thread-1");
        let window = thread_windows(cx)[0];
        let view = window.root(cx).unwrap();
        cx.condition(&view, |view, _| {
            matches!(bodies(view)[..], [Loadable::Ready(Body::Html(_))])
        })
        .await;

        let mut cx = VisualTestContext::from_window(window.into(), cx);
        for (link, url) in [
            ("message-1-0", "https://a.example/1"),
            ("message-1-1", "https://a.example/2"),
        ] {
            cx.run_until_parked();
            // The line is wider than the link at its start.
            let start = cx.debug_bounds(link).unwrap().origin;
            cx.simulate_click(start + point(px(6.), px(6.)), Modifiers::none());
            assert_eq!(cx.opened_url().as_deref(), Some(url));
        }
    }
}
