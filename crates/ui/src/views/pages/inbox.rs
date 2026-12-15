use gpui::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px, uniform_list,
};
use paperplane_core::ThreadSummary;

use crate::store::{AppStore, Loadable};
use crate::theme::Theme;
use crate::views::components::icon;
use crate::views::layout::{h_flex, page_layout, v_flex};
use crate::views::navigation::Page;
use crate::views::thread::{ThreadView, subject_label};

pub(crate) struct InboxPage {
    store: Entity<AppStore>,
    _subscriptions: Vec<Subscription>,
}

impl InboxPage {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let observe = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            _subscriptions: vec![observe],
        }
    }
}

impl Render for InboxPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let store = self.store.read(cx);
        let content = match store.inbox_state() {
            Loadable::Ready(threads) if !threads.is_empty() => {
                thread_list(self.store.clone(), threads.len())
            }
            Loadable::Failed(message) => placeholder(message.clone(), &theme),
            Loadable::Loading => placeholder("Loading…".to_owned(), &theme),
            Loadable::Ready(_) if store.is_syncing() => {
                placeholder("Getting your mail…".to_owned(), &theme)
            }
            Loadable::Ready(_) => placeholder("Nothing in Inbox yet".to_owned(), &theme),
        };
        // 07-gmail-sync step 09 moves this to a footer with the rest of the sync's status.
        let error = store.sync_error().map(|error| {
            div()
                .text_sm()
                .text_color(theme.danger)
                .child(error.to_owned())
        });
        page_layout(Page::Inbox.label())
            .children(error)
            .child(content)
    }
}

fn placeholder(text: String, theme: &Theme) -> AnyElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .text_color(theme.text_muted)
        .child(icon(Page::Inbox.icon(), px(40.), theme.text_muted))
        .child(text)
        .into_any_element()
}

fn thread_list(store: Entity<AppStore>, count: usize) -> AnyElement {
    uniform_list("threads", count, move |range, _, cx| {
        let theme = *Theme::get(cx);
        let Loadable::Ready(threads) = store.read(cx).inbox_state() else {
            return vec![];
        };
        let visible = threads.get(range).unwrap_or_default();
        visible.iter().map(|t| thread_row(t, &theme)).collect()
    })
    .flex_1()
    .min_h_0()
    .into_any_element()
}

fn thread_row(thread: &ThreadSummary, theme: &Theme) -> impl IntoElement + use<> {
    let (id, subject) = (thread.id, thread.subject.clone());
    let selector = format!("thread-{}", id.get());
    let hover = theme.surface;
    let (dot, weight) = if thread.unread {
        (theme.text, FontWeight::SEMIBOLD)
    } else {
        (gpui::transparent_black(), FontWeight::NORMAL)
    };
    h_flex()
        .id(selector.clone())
        .debug_selector(|| selector)
        .w_full()
        .h(px(60.))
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
                .gap_0p5()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(weight)
                        .child(subject_label(&thread.subject)),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(thread.snippet.clone()),
                ),
        )
}
