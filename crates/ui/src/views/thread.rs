//! A window with the messages of one thread.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, TaskExt as _, Window, WindowBounds, WindowOptions, div, px, size,
};
use paperplane_core::{CoreResult, MessageBody, MessageHeader, MessageId, Thread, ThreadId};

use crate::bridge;
use crate::dates;
use crate::html;
use crate::store::{AppStore, Loadable, StoreEvent};
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::CollapsingTitle;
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
    title: Entity<CollapsingTitle>,
    scroll: ScrollHandle,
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
            app_owns_titlebar_drag: true,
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
        let scroll = ScrollHandle::new();
        let mut this = Self {
            id,
            title: cx.new(|_| CollapsingTitle::new(subject, scroll.clone())),
            scroll,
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let title_height = self.title.read(cx).full_height(window);
        let title = self.title.clone();
        let content = div()
            .id("messages")
            .debug_selector(|| "messages".to_owned())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(move |event, window, cx| {
                title.update(cx, |title, cx| title.on_scroll(event, window, cx));
            })
            .child(div().h(title_height));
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
        div()
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(BODY_FONT)
            .child(content)
            .child(self.title.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{
        Modifiers, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext,
        WindowHandle, point,
    };
    use paperplane_core::{CoreError, MailChanges, Timestamp};

    use super::*;
    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, start, wait_for_threads,
    };
    use crate::views::RootView;
    use crate::window::TITLE_BAR_HEIGHT;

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
        view.read_with(cx, |view, cx| assert_eq!(view.title.read(cx).text, "Hello"));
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

    async fn open_message(
        cx: &mut TestAppContext,
        subject: &str,
        text: &str,
    ) -> (VisualTestContext, Entity<ThreadView>) {
        let messages = vec![inbox_message("m1", "t1", subject)];
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        provider.set_body("m1", body(text));
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        click(cx, "thread-1");
        let window = thread_windows(cx)[0];
        let view = window.root(cx).unwrap();
        wait_for_bodies(cx, &view, vec![plain(text)]).await;
        let cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        (cx, view)
    }

    fn scroll(cx: &mut VisualTestContext, delta: ScrollDelta, touch_phase: TouchPhase) {
        let position = cx.debug_bounds("messages").unwrap().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta,
            touch_phase,
            ..Default::default()
        });
        cx.run_until_parked();
    }

    fn swipe(cx: &mut VisualTestContext, up_by: f32, touch_phase: TouchPhase) {
        let delta = ScrollDelta::Pixels(point(px(0.), px(-up_by)));
        scroll(cx, delta, touch_phase);
    }

    /// Lets a scroll come to rest, and the title with it.
    fn settle(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(Duration::from_millis(150));
        finish_animations(cx);
    }

    fn bar_height(cx: &mut VisualTestContext) -> Pixels {
        cx.debug_bounds("title-bar").unwrap().size.height
    }

    #[gpui::test]
    async fn the_title_shrinks_into_the_title_bar_and_stays_there(cx: &mut TestAppContext) {
        let (mut cx, _view) = open_message(cx, "Hello", &"A line\n".repeat(100)).await;
        let cx = &mut cx;
        let (large, title) = (bar_height(cx), cx.debug_bounds("title").unwrap());

        swipe(cx, 20., TouchPhase::Started);
        assert_eq!(bar_height(cx), large - px(20.));
        let smaller = cx.debug_bounds("title").unwrap();
        assert!(smaller.size.height < title.size.height);
        assert!(smaller.top() < title.top() && smaller.left() > title.left());

        swipe(cx, 500., TouchPhase::Moved);
        assert_eq!(bar_height(cx), TITLE_BAR_HEIGHT);
        let small = cx.debug_bounds("title").unwrap();
        assert!((small.center().y - TITLE_BAR_HEIGHT / 2.).abs() <= px(1.));
        assert!(small.left() > px(78.), "it is clear of the close buttons");
        swipe(cx, 100., TouchPhase::Ended);
        settle(cx);
        assert_eq!(cx.debug_bounds("title").unwrap(), small);

        swipe(cx, -1000., TouchPhase::Moved);
        assert_eq!(cx.debug_bounds("title").unwrap(), title);
    }

    #[gpui::test]
    async fn a_title_let_go_in_between_settles(cx: &mut TestAppContext) {
        let (mut cx, _view) = open_message(cx, "Hello", &"A line\n".repeat(100)).await;
        let cx = &mut cx;
        let large = bar_height(cx);

        swipe(cx, 15., TouchPhase::Started);
        settle(cx);
        assert_eq!(bar_height(cx), large - px(15.), "a finger still holds it");
        swipe(cx, 0., TouchPhase::Ended);
        settle(cx);
        assert_eq!(bar_height(cx), large);

        swipe(cx, 40., TouchPhase::Started);
        swipe(cx, 0., TouchPhase::Ended);
        settle(cx);
        assert_eq!(bar_height(cx), TITLE_BAR_HEIGHT);
        swipe(cx, -1000., TouchPhase::Moved);

        scroll(cx, ScrollDelta::Lines(point(0., -0.2)), TouchPhase::Moved);
        settle(cx);
        assert_eq!(bar_height(cx), TITLE_BAR_HEIGHT, "a wheel is never undone");
    }

    #[gpui::test]
    async fn a_long_title_wraps_once_until_it_is_small(cx: &mut TestAppContext) {
        let subject = "A long subject that goes on ".repeat(12);
        let (mut cx, _view) = open_message(cx, subject.trim(), &"A line\n".repeat(100)).await;
        let cx = &mut cx;
        let title = cx.debug_bounds("title").unwrap();
        assert!(title.size.height > px(50.));
        assert!(title.bottom() < bar_height(cx));

        swipe(cx, 500., TouchPhase::Moved);
        let small = cx.debug_bounds("title").unwrap();
        assert!(small.size.height < px(25.));
        assert!(small.bottom() < TITLE_BAR_HEIGHT);
    }
}
