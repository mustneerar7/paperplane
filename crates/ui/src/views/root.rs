//! The window root view: the heading, the counter, and the latest error.

use gpui::{
    AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div,
};

use crate::store::{AppStore, StoreEvent};
use crate::theme::Theme;
use crate::views::counter::CounterView;

pub(crate) struct RootView {
    counter: Entity<CounterView>,
    last_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl RootView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let errors = cx.subscribe(&store, |this, _, event: &StoreEvent, cx| match event {
            StoreEvent::Error(message) => {
                this.last_error = Some(message.clone().into());
                cx.notify();
            }
        });
        let counter = cx.new(CounterView::new);
        counter.read(cx).focus_handle(cx).focus(window, cx);
        Self {
            counter,
            last_error: None,
            _subscriptions: vec![errors],
        }
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_6()
            .bg(theme.background)
            .text_color(theme.text)
            .child(div().text_2xl().child("A paperplane has flown"))
            .child(self.counter.clone())
            .children(self.last_error.clone().map(|message| {
                div()
                    .absolute()
                    .bottom_4()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(message)
            }))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::actions::Increment;
    use crate::test_support::{FailingSettings, core_with, memory_core, start, wait_for_counter};

    #[gpui::test]
    async fn keys_and_actions_reach_the_counter_without_a_click(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let (root, cx) = cx.add_window_view(RootView::new);
        wait_for_counter(cx, &store, 0).await;

        // RootView focuses the counter, so the "up" binding is live straight away.
        cx.simulate_keystrokes("up");
        wait_for_counter(cx, &store, 1).await;
        cx.dispatch_action(Increment);
        wait_for_counter(cx, &store, 2).await;

        root.read_with(cx, |root, cx| {
            assert_eq!(root.counter.read(cx).value_label(cx), "2");
        });
    }

    #[gpui::test]
    async fn a_store_error_shows_at_the_bottom(cx: &mut TestAppContext) {
        let store = start(cx, core_with(FailingSettings::writes()));
        let (root, cx) = cx.add_window_view(RootView::new);
        wait_for_counter(cx, &store, 0).await;

        cx.dispatch_action(Increment);
        cx.condition(&root, |root, _| root.last_error.is_some())
            .await;
    }
}
