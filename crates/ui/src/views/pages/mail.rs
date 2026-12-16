use gpui::{
    AnimationExt, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, RenderOnce, SharedString, SpringAnimation, SpringConfig,
    StatefulInteractiveElement, Styled, Subscription, UniformListScrollHandle, Window, div, px,
    uniform_list,
};
use jiff::ZonedDateTime;
use paperplane_core::ThreadSummary;

use crate::dates;
use crate::store::{AppStore, Loadable};
use crate::theme::Theme;
use crate::views::components::{Dropdown, IconName, icon};
use crate::views::layout::{h_flex, page_layout, v_flex};
use crate::views::list_options::list_options;
use crate::views::navigation::label_look;
use crate::views::sync_warning::SyncWarning;
use crate::views::thread::{ThreadView, subject_label};

/// How near the end of the list the next page is asked for, in rows.
const LOAD_AHEAD: usize = 30;

const ROW_HEIGHT: Pixels = px(40.);
const PREVIEW_HEIGHT: Pixels = px(20.);

const PREVIEW_SPRING: SpringConfig = SpringConfig {
    stiffness: 900.,
    damping: 60.,
    mass: 1.,
};

/// The threads of the selected label.
pub(crate) struct MailPage {
    store: Entity<AppStore>,
    warning: Entity<SyncWarning>,
    options: Entity<Dropdown>,
    _subscriptions: Vec<Subscription>,
}

impl MailPage {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let observe = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            warning: cx.new(|cx| SyncWarning::new(window, cx)),
            options: cx.new(|cx| list_options(window, cx)),
            _subscriptions: vec![observe],
        }
    }
}

impl Render for MailPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                    count: threads.len(),
                    previews: 1.,
                };
                let previews = if store.shows_previews() { 1. } else { 0. };
                let slide = SpringAnimation::new(PREVIEW_SPRING)
                    .to(previews)
                    .with_epsilon(0.001);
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
                placeholder(icon, text, &theme).into_any_element()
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
    count: usize,
    /// How much of each preview shows, from 0 to 1.
    previews: f32,
}

struct ListScroll {
    handle: UniformListScrollHandle,
    row_height: Pixels,
}

impl ListScroll {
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
            count,
            previews,
        } = self;
        // The list lays rows out in whole device pixels, and the scroll has to match that.
        let row_height = window.pixel_snap(ROW_HEIGHT + PREVIEW_HEIGHT * previews);
        let scroll = window.use_keyed_state(format!("{id}-scroll"), cx, |_, _| ListScroll {
            handle: UniformListScrollHandle::new(),
            row_height,
        });
        let handle = scroll.update(cx, |scroll, _| {
            scroll.resize_rows(row_height);
            scroll.handle.clone()
        });
        uniform_list(id, count, move |range, _, cx: &mut App| {
            if range.end + LOAD_AHEAD >= count && store.read(cx).can_load_more() {
                // The store cannot change while the list is being drawn.
                let store = store.clone();
                cx.defer(move |cx| store.update(cx, |store, cx| store.load_more(cx)));
            }
            let theme = *Theme::get(cx);
            let Loadable::Ready(threads) = store.read(cx).threads_state() else {
                return vec![];
            };
            let now = ZonedDateTime::now();
            let visible = threads.get(range).unwrap_or_default();
            visible
                .iter()
                .map(|thread| thread_row(thread, previews, &now, &theme))
                .collect()
        })
        .track_scroll(&handle)
        .flex_1()
        .min_h_0()
        // Lines the unread dots up with the title.
        .px_5()
        .py_2()
        .debug_selector(|| "threads".to_owned())
    }
}

fn thread_row(
    thread: &ThreadSummary,
    previews: f32,
    now: &ZonedDateTime,
    theme: &Theme,
) -> impl IntoElement + use<> {
    let (id, subject) = (thread.id, thread.subject.clone());
    let selector = format!("thread-{}", id.get());
    let hover = theme.surface;
    let (dot, weight) = if thread.unread {
        (theme.text, FontWeight::SEMIBOLD)
    } else {
        (gpui::transparent_black(), FontWeight::NORMAL)
    };
    let preview = (previews > 0.).then(|| {
        // Held at the bottom, so the text slides out from under the subject as this grows.
        div()
            .relative()
            .h(PREVIEW_HEIGHT * previews)
            .overflow_hidden()
            .opacity(previews)
            .child(
                div()
                    .debug_selector(|| format!("preview-{}", id.get()))
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .line_height(px(18.))
                    .text_color(theme.text_muted)
                    .child(thread.snippet.clone()),
            )
    });
    let first_line = h_flex()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_weight(weight)
                .child(subject_label(&thread.subject)),
        )
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted)
                .child(dates::short(thread.last_message_at, now)),
        );
    h_flex()
        .id(selector.clone())
        .debug_selector(|| selector)
        .w_full()
        .h(ROW_HEIGHT + PREVIEW_HEIGHT * previews)
        .px_3()
        .gap_3()
        .rounded(px(8.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(move |_, _, cx| ThreadView::open(id, &subject, cx))
        .child(div().flex_shrink_0().size(px(7.)).rounded_full().bg(dot))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(first_line)
                .children(preview),
        )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{ScrollDelta, ScrollEvent, TestAppContext, point};

    use super::*;
    use crate::test_support::{
        core_with_mail, finish_animations, inbox_message, start, wait_for_threads,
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
}
