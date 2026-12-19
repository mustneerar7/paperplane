use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnimationExt, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, RenderOnce, SharedString, SpringAnimation,
    StatefulInteractiveElement, Styled, Subscription, Task, UniformListScrollHandle, Window, div,
    px, uniform_list,
};
use jiff::ZonedDateTime;
use paperplane_core::{Label, ReplyKind, SystemLabel, ThreadAction, ThreadId, ThreadSummary};

use crate::dates;
use crate::store::{AppStore, Loadable};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, Dropdown, IconName, icon};
use crate::views::compose::ComposeView;
use crate::views::layout::{SLIDE, h_flex, page_layout, v_flex};
use crate::views::list_options::list_options;
use crate::views::navigation::label_look;
use crate::views::pull_to_refresh::{PullToRefresh, pull_to_refresh};
use crate::views::sync_warning::SyncWarning;
use crate::views::thread::{ThreadView, subject_label};

/// How near the end of the list the next page is asked for, in rows.
const LOAD_AHEAD: usize = 30;

const ROW_HEIGHT: Pixels = px(40.);
const PREVIEW_HEIGHT: Pixels = px(20.);

const ACTION_SIZE: Pixels = px(28.);
const ACTIONS_GAP: Pixels = px(8.);

const SCROLL_END: Duration = Duration::from_millis(120);

/// The threads of the selected label.
pub(crate) struct MailPage {
    store: Entity<AppStore>,
    warning: Entity<SyncWarning>,
    options: Entity<Dropdown>,
    refresh: Entity<PullToRefresh>,
    _subscriptions: Vec<Subscription>,
}

impl MailPage {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let refresh = cx.new(PullToRefresh::new);
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe(&refresh, |_, _, cx| cx.notify()),
        ];
        Self {
            store,
            warning: cx.new(|cx| SyncWarning::new(window, cx)),
            options: cx.new(|cx| list_options(window, cx)),
            refresh,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for MailPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let store = self.store.read(cx);
        let look = store.selected_label().map(label_look);
        let (name, icon) = look.map_or(("Inbox".into(), IconName::Tray), |l| (l.name, l.icon));

        let content = match store.threads_state() {
            Loadable::Ready(threads) if !threads.is_empty() => {
                // An id for each label gives each its own scroll position.
                let label = store.selected_label().map_or(0, |l| l.id.get());
                let list = ThreadList {
                    id: format!("threads-{label}").into(),
                    store: self.store.clone(),
                    refresh: self.refresh.clone(),
                    label: store.selected_label().and_then(Label::system),
                    count: threads.len(),
                    previews: 1.,
                };
                let previews = if store.shows_previews() { 1. } else { 0. };
                let slide = SpringAnimation::new(SLIDE).to(previews).with_epsilon(0.001);
                list.with_spring("previews", slide, |list, previews| ThreadList {
                    previews,
                    ..list
                })
                .into_any_element()
            }
            Loadable::Ready(_) => {
                let text = if let Some(problem) = store.sync_problem() {
                    problem.message().to_owned()
                } else if store.is_syncing() {
                    "Getting your mail…".into()
                } else {
                    format!("Nothing in {name}")
                };
                let page = placeholder(icon, text, &theme);
                pull_to_refresh(&self.refresh, || true, page, window, cx).into_any_element()
            }
            Loadable::Failed(message) => {
                placeholder(icon, message.clone(), &theme).into_any_element()
            }
            // Loading takes a moment, so a message would only flash.
            Loadable::Loading => div().flex_1().into_any_element(),
        };
        let trailing = h_flex()
            .flex_none()
            .gap_1()
            .child(self.warning.clone())
            .child(self.options.clone())
            .into_any_element();
        page_layout(name, Some(trailing), v_flex().child(content), &theme)
    }
}

fn placeholder(name: IconName, text: impl Into<SharedString>, theme: &Theme) -> gpui::Div {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .text_color(theme.text_muted)
        .child(icon(name, px(40.), theme.text_muted))
        .child(text.into())
}

#[derive(IntoElement)]
struct ThreadList {
    id: SharedString,
    store: Entity<AppStore>,
    refresh: Entity<PullToRefresh>,
    label: Option<SystemLabel>,
    count: usize,
    /// How much of each preview shows, from 0 to 1.
    previews: f32,
}

struct ListState {
    handle: UniformListScrollHandle,
    row_height: Pixels,
    hovered: Option<ThreadId>,
    /// Running while the list scrolls, when rows only pass under the pointer.
    scrolling: Option<Task<()>>,
}

impl ListState {
    fn hover(&mut self, id: ThreadId, is_hovered: bool, cx: &mut Context<Self>) {
        // Moving between rows, the new one can report before the old one.
        if is_hovered {
            self.hovered = Some(id);
        } else if self.hovered == Some(id) {
            self.hovered = None;
        }
        cx.notify();
    }

    fn on_scroll(&mut self, cx: &mut Context<Self>) {
        self.scrolling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SCROLL_END).await;
            let _ = this.update(cx, |this, cx| {
                this.scrolling = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Keeps the same rows in view when the height of every row changes.
    fn resize_rows(&mut self, row_height: Pixels) {
        if self.row_height != row_height {
            let handle = self.handle.0.borrow().base_handle.clone();
            let mut offset = handle.offset();
            offset.y *= row_height / self.row_height;
            handle.set_offset(offset);
            self.row_height = row_height;
        }
    }
}

impl RenderOnce for ThreadList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            store,
            refresh,
            label,
            count,
            previews,
        } = self;
        // The list lays rows out in whole device pixels, and the scroll has to match that.
        let row_height = window.pixel_snap(ROW_HEIGHT + PREVIEW_HEIGHT * previews);
        let list = window.use_keyed_state(format!("{id}-state"), cx, |_, _| ListState {
            handle: UniformListScrollHandle::new(),
            row_height,
            hovered: None,
            scrolling: None,
        });
        let pulling = refresh.read(cx).is_moving();
        let (handle, active) = list.update(cx, |list, _| {
            list.resize_rows(row_height);
            let still = list.scrolling.is_none() && !pulling;
            let active = list.hovered.filter(|_| still);
            (list.handle.clone(), active)
        });
        let scrolled = list.clone();
        let scroll = handle.0.borrow().base_handle.clone();
        let list = uniform_list(id, count, move |range, _, cx: &mut App| {
            if range.end + LOAD_AHEAD >= count && store.read(cx).can_load_more() {
                // The store cannot change while the list is being drawn.
                let store = store.clone();
                cx.defer(move |cx| store.update(cx, |store, cx| store.load_more(cx)));
            }
            let Loadable::Ready(threads) = store.read(cx).threads_state() else {
                return vec![];
            };
            let now = ZonedDateTime::now();
            let visible = threads.get(range).unwrap_or_default();
            visible
                .iter()
                .map(|thread| {
                    let row = ThreadRow {
                        thread: thread.clone(),
                        label,
                        date: dates::short(thread.last_message_at, &now).into(),
                        previews,
                        actions: 0.,
                        list: list.clone(),
                    };
                    let actions = if active == Some(thread.id) { 1. } else { 0. };
                    let slide = SpringAnimation::new(SLIDE).to(actions).with_epsilon(0.001);
                    let id = SharedString::from(format!("actions-{}", thread.id.get()));
                    row.with_spring(id, slide, |row, actions| ThreadRow { actions, ..row })
                })
                .collect()
        })
        .on_scroll(move |_, _, cx| scrolled.update(cx, |list, cx| list.on_scroll(cx)))
        .track_scroll(&handle)
        .flex_1()
        .min_h_0()
        // Lines the unread dots up with the title.
        .px_5()
        .py_2()
        .debug_selector(|| "threads".to_owned());
        let at_top = move || scroll.offset().y >= px(0.);
        pull_to_refresh(&refresh, at_top, list, window, cx)
    }
}

#[derive(IntoElement)]
struct ThreadRow {
    thread: ThreadSummary,
    label: Option<SystemLabel>,
    date: SharedString,
    previews: f32,
    actions: f32,
    list: Entity<ListState>,
}

impl RenderOnce for ThreadRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let Self {
            thread,
            label,
            date,
            previews,
            actions,
            list,
        } = self;
        let id = thread.id;
        let selector = format!("thread-{}", id.get());
        let actions = (actions > 0.).then(|| thread_actions(&thread, label, actions));
        let subject = subject_label(&thread.subject);
        // An unread thread's subject is bold too, so a star can take over its dot.
        let dot = if thread.starred {
            Some(theme.star)
        } else {
            thread.unread.then_some(theme.text)
        };
        let text = h_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(7.))
                    .rounded_full()
                    .when_some(dot, |this, color| this.bg(color)),
            )
            .child(
                v_flex()
                    .debug_selector(|| format!("text-{}", id.get()))
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_4()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .when(thread.unread, |text| {
                                        text.font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .child(subject),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(date),
                            ),
                    )
                    .children((previews > 0.).then(|| preview(&thread, previews, &theme))),
            );
        h_flex()
            .id(selector.clone())
            .debug_selector(|| selector)
            .w_full()
            .h(ROW_HEIGHT + PREVIEW_HEIGHT * previews)
            .px_3()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |style| style.bg(theme.surface))
            .on_hover(move |is_hovered, _, cx| {
                list.update(cx, |list, cx| list.hover(id, *is_hovered, cx));
            })
            .on_click(move |_, _, cx| ThreadView::open(id, &thread.subject, cx))
            .child(text)
            .children(actions)
    }
}

fn preview(thread: &ThreadSummary, shown: f32, theme: &Theme) -> gpui::Div {
    let id = thread.id.get();
    // Held at the bottom, so the text slides out from under the subject as this grows.
    div()
        .relative()
        .h(PREVIEW_HEIGHT * shown)
        .overflow_hidden()
        .opacity(shown)
        .child(
            div()
                .debug_selector(|| format!("preview-{id}"))
                .absolute()
                .bottom_0()
                .w_full()
                .truncate()
                .text_xs()
                .line_height(px(18.))
                .text_color(theme.text_muted)
                .child(thread.snippet.clone()),
        )
}

fn thread_actions(thread: &ThreadSummary, label: Option<SystemLabel>, shown: f32) -> gpui::Div {
    let id = thread.id;
    let button = |name: &str, tooltip: &'static str, icon: IconName| {
        Button::new(format!("{name}-{}", id.get()))
            .icon(icon)
            .variant(ButtonVariant::OnSurface)
            .tooltip(tooltip)
    };
    let change = |button: Button, action: ThreadAction| {
        button.on_click(move |event, _, cx| {
            // Or the row would open the thread too.
            cx.stop_propagation();
            // The next row is under the pointer by the second click of a double click.
            if event.click_count() == 1 {
                let store = AppStore::global(cx);
                store.update(cx, |store, cx| store.change_thread(id, action, cx));
            }
        })
    };

    let delete_or_restore = if label == Some(SystemLabel::Trash) {
        let restore = button("restore", "Restore to Inbox", IconName::TrayArrowDown);
        change(restore, ThreadAction::Restore)
    } else {
        let delete = button("delete", "Delete", IconName::Trash);
        change(
            delete.variant(ButtonVariant::Destructive),
            ThreadAction::Trash,
        )
    };
    let reply = button("reply", "Reply", IconName::ArrowBendUpLeft);
    let reply = reply.on_click(move |event, _, cx| {
        cx.stop_propagation();
        if event.click_count() == 1 {
            let opening = ComposeView::open_reply(id, None, ReplyKind::Reply, cx);
            let store = AppStore::global(cx);
            store.update(cx, |store, cx| store.show_failure(opening, cx));
        }
    });
    let archive = button("archive", "Archive", IconName::Archive);
    let star = if thread.starred {
        let star = button("star", "Remove star", IconName::StarFill);
        change(star, ThreadAction::Unstar)
    } else {
        change(button("star", "Star", IconName::Star), ThreadAction::Star)
    };
    let read = if thread.unread {
        let read = button("read", "Mark as read", IconName::EnvelopeOpen);
        change(read, ThreadAction::MarkRead)
    } else {
        let read = button("read", "Mark as unread", IconName::EnvelopeSimple);
        change(read, ThreadAction::MarkUnread)
    };
    let buttons: Vec<Button> = [
        Some(delete_or_restore),
        Some(reply),
        (label == Some(SystemLabel::Inbox)).then(|| change(archive, ThreadAction::Archive)),
        Some(star),
        Some(read),
    ]
    .into_iter()
    .flatten()
    .collect();

    let width = buttons.iter().map(|_| ACTION_SIZE).sum::<Pixels>();
    div()
        .relative()
        .flex_none()
        .w((width + ACTIONS_GAP) * shown)
        .h(ACTION_SIZE)
        .overflow_hidden()
        .opacity(shown)
        .child(
            h_flex()
                .absolute()
                .left(ACTIONS_GAP)
                .w(width)
                .children(buttons),
        )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use futures::StreamExt as _;
    use gpui::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point};
    use paperplane_core::test_support::{FakeMailProvider, MailCall};
    use paperplane_core::{AuthError, CoreError, MessageBody};

    use super::*;
    use crate::store::{LoginState, StoreEvent, SyncProblem};
    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, start, wait_for_threads,
    };
    use crate::views::RootView;

    #[gpui::test]
    async fn scrolling_near_the_end_loads_the_next_page(cx: &mut TestAppContext) {
        let messages = (0..150)
            .map(|i| inbox_message(&format!("m{i}"), &format!("t{i}"), "Hello"))
            .collect();
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        wait_for_threads(cx, &store, 100).await;
        cx.run_until_parked();

        let list = cx.debug_bounds("threads").unwrap();
        cx.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-80. * 60.))),
            ..Default::default()
        });
        wait_for_threads(cx, &store, 150).await;
    }

    #[gpui::test]
    async fn hiding_previews_slides_and_keeps_the_same_rows_in_view(cx: &mut TestAppContext) {
        let messages = (0..90)
            .map(|i| inbox_message(&format!("m{i}"), &format!("t{i}"), "Hello"))
            .collect();
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 90).await;
        cx.run_until_parked();

        let list = cx.debug_bounds("threads").unwrap();
        cx.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-30. * 60.))),
            ..Default::default()
        });
        cx.run_until_parked();
        let id = store.read_with(cx, |store, _| match store.threads_state() {
            Loadable::Ready(threads) => threads[30].id.get(),
            _ => unreachable!("the threads are loaded"),
        });
        let row: &'static str = format!("thread-{id}").leak();
        let before = cx.debug_bounds(row).unwrap();
        assert_eq!(before.size.height, px(60.));

        store.update(cx, |store, cx| store.set_shows_previews(false, cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let halfway = cx.debug_bounds(row).unwrap();
        assert!(halfway.size.height < px(60.) && halfway.size.height > px(40.));
        assert!((halfway.top() - before.top()).abs() < px(1.));

        finish_animations(cx);
        let after = cx.debug_bounds(row).unwrap();
        assert_eq!(after.size.height, px(40.));
        assert!((after.top() - before.top()).abs() < px(1.));
    }

    async fn inbox(
        cx: &mut TestAppContext,
        count: usize,
    ) -> (
        Entity<AppStore>,
        Arc<FakeMailProvider>,
        &mut VisualTestContext,
    ) {
        let messages = (0..count)
            .map(|i| inbox_message(&format!("m{i}"), &format!("t{i}"), "Hello"))
            .collect();
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        wait_for_threads(cx, &store, count).await;
        cx.run_until_parked();
        (store, provider, cx)
    }

    fn point_at(cx: &mut VisualTestContext, selector: &'static str) {
        let target = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_mouse_move(target, None, Modifiers::none());
        finish_animations(cx);
    }

    fn first(store: &AppStore) -> ThreadSummary {
        match store.threads_state() {
            Loadable::Ready(threads) => threads[0].clone(),
            _ => unreachable!("the threads are loaded"),
        }
    }

    #[gpui::test]
    async fn pointing_at_a_thread_pushes_its_text_aside_for_the_actions(cx: &mut TestAppContext) {
        let (_store, _provider, cx) = inbox(cx, 3).await;
        let before = cx.debug_bounds("text-1").unwrap();
        assert!(cx.debug_bounds("archive-1").is_none());

        let row = cx.debug_bounds("thread-1").unwrap().center();
        cx.simulate_mouse_move(row, None, Modifiers::none());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let partway = cx.debug_bounds("text-1").unwrap();
        finish_animations(cx);
        let after = cx.debug_bounds("text-1").unwrap();
        assert!(before.right() > partway.right() && partway.right() > after.right());
        assert_eq!(before.left(), after.left());

        let mut left = after.right();
        for name in ["delete-1", "reply-1", "archive-1", "star-1", "read-1"] {
            let button = cx.debug_bounds(name).expect(name);
            assert!(button.left() >= left && button.right() <= before.right());
            left = button.right();
        }

        point_at(cx, "thread-2");
        assert!(cx.debug_bounds("archive-1").is_none());
        assert_eq!(cx.debug_bounds("text-1").unwrap(), before);
        assert!(cx.debug_bounds("archive-2").is_some());
    }

    #[gpui::test]
    async fn the_actions_stay_away_while_the_list_scrolls(cx: &mut TestAppContext) {
        let (_store, _provider, cx) = inbox(cx, 90).await;
        point_at(cx, "thread-2");
        assert!(cx.debug_bounds("star-2").is_some());

        let position = cx.debug_bounds("thread-2").unwrap().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            ..Default::default()
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("star-3").is_none());

        finish_animations(cx);
        finish_animations(cx);
        assert!(cx.debug_bounds("star-2").is_none());
        assert!(cx.debug_bounds("star-3").is_some());
    }

    #[gpui::test]
    async fn the_reply_button_opens_a_reply_or_says_why_not(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 1).await;
        let mut events = cx.events(&store);
        point_at(cx, "thread-1");
        click(cx, "reply-1");
        let gone = CoreError::NotFound("message").user_message().to_owned();
        while events.next().await != Some(StoreEvent::Error(gone.clone())) {}

        provider.set_body("m0", MessageBody::default());
        click(cx, "reply-1");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.background_executor.run_until_parked();
            let windows = cx.cx.update(|cx| cx.windows());
            if windows
                .iter()
                .any(|w| w.downcast::<ComposeView>().is_some())
            {
                break;
            }
            assert!(Instant::now() < deadline, "no reply opened");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    async fn the_buttons_change_the_thread_without_opening_it(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 2).await;
        point_at(cx, "thread-1");
        provider.take_calls();

        click(cx, "star-1");
        store.read_with(cx, |store, _| assert!(first(store).starred));
        cx.condition(&store, |store, _| !store.is_changing()).await;
        click(cx, "read-1");
        store.read_with(cx, |store, _| assert!(first(store).unread));
        cx.condition(&store, |store, _| !store.is_changing()).await;
        click(cx, "delete-1");
        wait_for_threads(cx, &store, 1).await;
        cx.condition(&store, |store, _| !store.is_changing()).await;
        assert_eq!(cx.update(|_, cx| cx.windows().len()), 1);

        let changes: Vec<_> = provider
            .take_calls()
            .into_iter()
            .filter_map(|call| match call {
                MailCall::Change(thread, _, action) => Some((thread, action)),
                _ => None,
            })
            .collect();
        let expected = [
            ThreadAction::Star,
            ThreadAction::MarkUnread,
            ThreadAction::Trash,
        ];
        assert_eq!(changes, expected.map(|action| ("t1".to_owned(), action)));
    }

    #[gpui::test]
    async fn a_thread_in_the_trash_can_be_restored_to_the_inbox(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 2).await;
        point_at(cx, "thread-1");
        assert!(cx.debug_bounds("restore-1").is_none());
        click(cx, "delete-1");
        wait_for_threads(cx, &store, 1).await;
        cx.condition(&store, |store, _| !store.is_changing()).await;

        let show = |cx: &mut VisualTestContext, label| {
            store.update(cx, |store, cx| {
                let found = store.labels().iter().find(|l| l.system() == Some(label));
                let id = found.unwrap().id;
                store.select_label(id, cx);
            });
        };
        show(cx, SystemLabel::Trash);
        wait_for_threads(cx, &store, 1).await;
        point_at(cx, "thread-1");
        assert!(cx.debug_bounds("delete-1").is_none());
        provider.take_calls();
        click(cx, "restore-1");
        wait_for_threads(cx, &store, 0).await;
        cx.condition(&store, |store, _| !store.is_changing()).await;
        let restore = MailCall::Change("t1".into(), "m1".into(), ThreadAction::Restore);
        assert!(provider.take_calls().contains(&restore));

        show(cx, SystemLabel::Inbox);
        wait_for_threads(cx, &store, 2).await;
    }

    #[gpui::test]
    async fn a_refused_change_is_taken_back_and_explained(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 2).await;
        provider.expect_change(Err(AuthError::MissingScope.into()));
        point_at(cx, "thread-1");
        click(cx, "archive-1");
        cx.condition(&store, |store, _| {
            matches!(&store.sync_problems()[..], [(_, SyncProblem::ReadOnly)])
        })
        .await;
        wait_for_threads(cx, &store, 2).await;

        click(cx, "sync-warning");
        click(cx, "fix-sign-in-1");
        store.read_with(cx, |store, _| {
            assert_ne!(store.login_state(), &LoginState::Idle, "a sign-in started");
        });
    }
}
