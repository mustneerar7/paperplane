use gpui::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, px, uniform_list,
};
use jiff::ZonedDateTime;
use paperplane_core::ThreadSummary;

use crate::actions::ShowAccounts;
use crate::dates;
use crate::store::{AppStore, Loadable};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, Dropdown, IconName, icon};
use crate::views::layout::{h_flex, page_layout, v_flex};
use crate::views::list_options::list_options;
use crate::views::navigation::label_look;
use crate::views::sync_warning::SyncWarning;
use crate::views::thread::{ThreadView, subject_label};

/// How near the end of the list the next page is asked for, in rows.
const LOAD_AHEAD: usize = 30;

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

        let signed_out = matches!(store.accounts_state(), Loadable::Ready(a) if a.is_empty());
        let content = if signed_out {
            placeholder(icon, "Sign in to see your mail here", &theme)
                .child(
                    Button::new("go-to-accounts")
                        .label("Go to Accounts")
                        .variant(ButtonVariant::Primary)
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ShowAccounts), cx);
                        }),
                )
                .into_any_element()
        } else {
            match store.threads_state() {
                Loadable::Ready(threads) if !threads.is_empty() => {
                    // An id for each label gives each its own scroll position.
                    let label = store.selected_label().map_or(0, |l| l.id.get());
                    thread_list(
                        format!("threads-{label}"),
                        self.store.clone(),
                        threads.len(),
                    )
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
            }
        };
        let trailing = h_flex()
            .flex_none()
            .gap_1()
            .child(self.warning.clone())
            .children((!signed_out).then(|| self.options.clone()))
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

fn thread_list(id: String, store: Entity<AppStore>, count: usize) -> AnyElement {
    uniform_list(
        SharedString::from(id),
        count,
        move |range, _, cx: &mut App| {
            if range.end + LOAD_AHEAD >= count && store.read(cx).can_load_more() {
                // The store cannot change while the list is being drawn.
                let store = store.clone();
                cx.defer(move |cx| store.update(cx, |store, cx| store.load_more(cx)));
            }
            let theme = *Theme::get(cx);
            let store = store.read(cx);
            let Loadable::Ready(threads) = store.threads_state() else {
                return vec![];
            };
            let now = ZonedDateTime::now();
            let visible = threads.get(range).unwrap_or_default();
            visible
                .iter()
                .map(|thread| thread_row(thread, store.shows_previews(), &now, &theme))
                .collect()
        },
    )
    .flex_1()
    .min_h_0()
    // Lines the unread dots up with the title.
    .px_5()
    .py_2()
    .debug_selector(|| "threads".to_owned())
    .into_any_element()
}

fn thread_row(
    thread: &ThreadSummary,
    with_preview: bool,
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
    let preview = with_preview.then(|| {
        div()
            .debug_selector(|| format!("preview-{}", id.get()))
            .truncate()
            .text_xs()
            .text_color(theme.text_muted)
            .child(thread.snippet.clone())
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
        .h(px(if with_preview { 60. } else { 40. }))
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
                .child(first_line)
                .children(preview),
        )
}

#[cfg(test)]
mod tests {
    use gpui::{ScrollDelta, ScrollEvent, TestAppContext, point};

    use super::*;
    use crate::test_support::{core_with_mail, inbox_message, start, wait_for_threads};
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
}
