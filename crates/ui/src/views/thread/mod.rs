//! A window with the messages of one thread, each with buttons to answer it. The shortcuts
//! answer the newest message. `files.rs` has the files that came with them.

mod files;

pub(crate) use files::SaveFile;

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TaskExt as _, Window, WindowBounds,
    WindowOptions, actions, div, px, size,
};
use paperplane_core::{
    CoreResult, MessageBody, MessageHeader, MessageId, ReplyKind, Thread, ThreadId,
};

use self::files::Files;
use crate::bridge;
use crate::dates;
use crate::html;
use crate::keys::{self, shared};
use crate::store::{AppStore, Loadable, StoreEvent};
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{
    Button, ButtonVariant, CollapsingTitle, IconName, error_bar, window_controls,
};
use crate::views::compose::ComposeView;
use crate::views::layout::{h_flex, v_flex};
use crate::window::{report_focus, titlebar};

actions!(thread, [Reply, ReplyAll, Forward, NextFiles, PreviousFiles]);

const CONTEXT: &str = "Thread";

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
    /// Only of messages that have some.
    files: HashMap<MessageId, Files>,
    save_panel: Option<Task<()>>,
    answering: Answering,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// The message to answer, or the newest one for `None`, and how.
type Answer = (Option<MessageId>, ReplyKind);

/// The reply or forward being prepared, which takes a moment if something has to be
/// downloaded first.
enum Answering {
    Idle,
    Preparing { _task: Task<()> },
    Failed(Answer, &'static str),
}

impl ThreadView {
    pub(crate) fn init(cx: &mut App) {
        let context = Some(CONTEXT);
        keys::bind(
            [
                // Wins over checking for mail, which has no context.
                shared("secondary-r", Reply, context),
                shared("secondary-shift-r", ReplyAll, context),
                shared("secondary-shift-f", Forward, context),
                shared("tab", NextFiles, context),
                shared("shift-tab", PreviousFiles, context),
            ],
            cx,
        );
        Self::bind_file_keys(cx);
    }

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
            files: HashMap::new(),
            save_panel: None,
            answering: Answering::Idle,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![changes],
        };
        // Shortcuts need something to have the focus.
        window.focus(&this.focus_handle, cx);
        this.reload(cx);
        this
    }

    fn answer(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.answering, Answering::Preparing { .. }) {
            return;
        }
        let (message, kind) = answer;
        let opening = ComposeView::open_reply(self.id, message, kind, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |this, cx| {
                this.answering = match opened {
                    Ok(()) => Answering::Idle,
                    Err(error) => Answering::Failed(answer, error.user_message()),
                };
                cx.notify();
            });
        });
        self.answering = Answering::Preparing { _task: task };
        cx.notify();
    }

    fn answer_buttons(&self, message: MessageId, cx: &mut Context<Self>) -> Div {
        let busy = matches!(self.answering, Answering::Preparing { .. });
        let button = |name, tooltip, icon, kind| {
            Button::new(format!("{name}-{}", message.get()))
                .icon(icon)
                .variant(ButtonVariant::Ghost)
                .tooltip(tooltip)
                .disabled(busy)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    // The second click of a double click must not open a second window.
                    if event.click_count() == 1 {
                        this.answer((Some(message), kind), window, cx);
                    }
                }))
        };
        h_flex()
            .flex_none()
            .child(button(
                "reply",
                "Reply",
                IconName::ArrowBendUpLeft,
                ReplyKind::Reply,
            ))
            .child(button(
                "reply-all",
                "Reply all",
                IconName::ArrowBendDoubleUpLeft,
                ReplyKind::ReplyAll,
            ))
            .child(button(
                "forward",
                "Forward",
                IconName::ArrowBendUpRight,
                ReplyKind::Forward,
            ))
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
                    let (account, remote_id) = (thread.account, message.remote_id.clone());
                    let body = store.message_body(account, remote_id.clone());
                    bridge::run_core_with(cx, body, move |view: &mut Self, mut result, cx| {
                        if let Ok(body) = &mut result {
                            let files = body.attachments.take();
                            view.load_files(id, account, remote_id, files, cx);
                        }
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
        let document =
            cx.background_spawn(async move { html::parse(&html, &html::measure(fonts)) });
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

    fn message(
        &self,
        message: &MessageHeader,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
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
        // Not before the text, which would push them down.
        let files = match self.bodies.get(&message.id) {
            Some(Loadable::Ready(_)) => self.file_row(message.id, theme, window, cx),
            _ => None,
        };
        v_flex()
            .w_full()
            .px_8()
            .py_5()
            .gap_4()
            .border_t_1()
            .border_color(theme.divider)
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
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
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(dates::full(message.date)),
                            )
                            .child(self.answer_buttons(message.id, cx)),
                    ),
            )
            .child(body)
            .children(files)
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
                let messages = thread.messages.iter();
                content.children(
                    messages
                        .map(|m| self.message(m, &theme, window, cx))
                        .collect::<Vec<_>>(),
                )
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
        let error = match self.answering {
            Answering::Failed(answer, message) => {
                let retry = Button::new("retry").label("Retry").on_click(
                    cx.listener(move |this, _, window, cx| this.answer(answer, window, cx)),
                );
                let bar = error_bar("answer-error", message, Some(retry), &theme);
                Some(bar.mt_2().text_sm())
            }
            _ => None,
        };
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Reply, window, cx| {
                this.answer((None, ReplyKind::Reply), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ReplyAll, window, cx| {
                this.answer((None, ReplyKind::ReplyAll), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Forward, window, cx| {
                this.answer((None, ReplyKind::Forward), window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextFiles, window, cx| {
                this.move_focus(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousFiles, window, cx| {
                this.move_focus(-1, window, cx);
            }))
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(BODY_FONT)
            .child(div().flex_1().min_h_0().w_full().child(content))
            .children(error)
            .child(self.title.clone())
            .children(window_controls(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{
        Modifiers, OperatingSystem, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase,
        VisualTestContext, WindowHandle, point,
    };
    use paperplane_core::{CoreError, MailChanges, Timestamp};

    use super::*;
    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, run_on, start, wait_for_threads,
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

    /// The titles of the compose windows, once there are `count`.
    async fn answers(cx: &mut VisualTestContext, count: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.background_executor.run_until_parked();
            let windows = cx.cx.update(|cx| cx.windows()).into_iter();
            let windows: Vec<_> = windows
                .filter(|w| w.downcast::<ComposeView>().is_some())
                .collect();
            if windows.len() == count {
                let title = |w| VisualTestContext::from_window(w, cx).window_title();
                return windows.into_iter().filter_map(title).collect();
            }
            assert!(Instant::now() < deadline, "{} windows", windows.len());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    async fn shortcuts_and_buttons_answer_a_message(cx: &mut TestAppContext) {
        let (mut cx, view) = open_message(cx, "Hello", "Dear Ada").await;
        let cx = &mut cx;
        cx.update(|window, _| window.activate_window());
        cx.simulate_keystrokes("secondary-r");
        assert_eq!(answers(cx, 1).await, ["Re: Hello"]);
        cx.simulate_keystrokes("secondary-shift-r");
        answers(cx, 2).await;
        cx.simulate_keystrokes("secondary-shift-f");
        assert!(answers(cx, 3).await.contains(&"Fwd: Hello".to_owned()));
        for (button, count) in [("reply-1", 4), ("reply-all-1", 5), ("forward-1", 6)] {
            cx.condition(&view, |view, _| matches!(view.answering, Answering::Idle))
                .await;
            click(cx, button);
            answers(cx, count).await;
        }
    }

    #[gpui::test]
    async fn an_answer_that_fails_says_so_and_can_be_retried(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        click(cx, "thread-1");
        let window = thread_windows(cx)[0];
        let view = window.root(cx).unwrap();
        // The message has no body yet, so there is nothing to quote.
        let gone = CoreError::NotFound("message").user_message().to_owned();
        wait_for_bodies(cx, &view, vec![Loadable::Failed(gone)]).await;

        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let cx = &mut cx;
        click(cx, "reply-1");
        cx.condition(&view, |view, _| {
            matches!(view.answering, Answering::Failed(..))
        })
        .await;
        cx.simulate_resize(size(px(480.), px(360.)));
        cx.run_until_parked();
        let error = cx.debug_bounds("answer-error").unwrap();
        assert!(error.bottom() <= px(360.) && error.right() <= px(480.));

        provider.set_body("m1", body("Dear Ada"));
        click(cx, "retry");
        assert_eq!(answers(cx, 1).await, ["Re: Hello"]);
        cx.condition(&view, |view, _| matches!(view.answering, Answering::Idle))
            .await;
        cx.run_until_parked();
        assert!(cx.debug_bounds("answer-error").is_none());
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

    fn bar_height(cx: &mut VisualTestContext) -> gpui::Pixels {
        cx.debug_bounds("title-bar").unwrap().size.height
    }

    #[gpui::test]
    async fn the_title_shrinks_into_the_title_bar_and_stays_there(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Mac, cx);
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

    #[gpui::test]
    async fn on_windows_a_small_title_ends_before_the_buttons(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Windows, cx);
        let subject = "A long subject that goes on ".repeat(12);
        let (mut cx, _view) = open_message(cx, subject.trim(), &"A line\n".repeat(100)).await;
        let cx = &mut cx;
        cx.simulate_resize(size(px(480.), px(360.)));
        cx.run_until_parked();
        let large = cx.debug_bounds("title").unwrap();

        // Windows moves the window itself, so a press must not reach GPUI's own way to do it.
        cx.simulate_click(large.center(), Modifiers::none());
        swipe(cx, 500., TouchPhase::Moved);
        assert_eq!(bar_height(cx), TITLE_BAR_HEIGHT);
        let small = cx.debug_bounds("title").unwrap();
        assert_eq!(small.left(), large.left());
        assert!(small.right() <= cx.debug_bounds("window-minimize").unwrap().left());
    }
}
