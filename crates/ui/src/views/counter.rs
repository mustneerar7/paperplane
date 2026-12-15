//! The counter view: a card with the number between − and + buttons.

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};

use crate::actions::{COUNTER_CONTEXT, Decrement, Increment};
use crate::store::{AppStore, Loadable};
use crate::theme::Theme;
use crate::views::components::{Button, IconName, card, card_row, icon_tile};
use crate::views::layout::h_flex;

pub(crate) struct CounterView {
    store: Entity<AppStore>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl CounterView {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let observe = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![observe],
        }
    }

    // Action handlers. Keys reach them through the keymap, and the buttons call them
    // directly, so every way of changing the counter goes through these two functions.

    fn on_increment(&mut self, _: &Increment, _: &mut Window, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| store.increment(cx));
    }

    fn on_decrement(&mut self, _: &Decrement, _: &mut Window, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| store.decrement(cx));
    }
}

impl CounterView {
    // The text render() shows for the value; tests read it to see what the user sees.
    pub(crate) fn value_label(&self, cx: &App) -> SharedString {
        match self.store.read(cx).counter_state() {
            Loadable::Loading => "…".into(),
            Loadable::Ready(value) => value.to_string().into(),
            Loadable::Failed(message) => message.clone().into(),
        }
    }
}

impl Focusable for CounterView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CounterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let value = self.value_label(cx);

        let controls = h_flex()
            .gap_1()
            .child(Button::new("decrement").icon(IconName::Minus).on_click(
                cx.listener(|this, _, window, cx| this.on_decrement(&Decrement, window, cx)),
            ))
            .child(
                div()
                    .min_w(px(36.))
                    .max_w(px(160.))
                    .truncate()
                    .text_center()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(value),
            )
            .child(Button::new("increment").icon(IconName::Plus).on_click(
                cx.listener(|this, _, window, cx| this.on_increment(&Increment, window, cx)),
            ));

        card(&theme)
            .key_context(COUNTER_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_increment))
            .on_action(cx.listener(Self::on_decrement))
            .child(card_row(
                icon_tile(IconName::Hash, &theme),
                "Counter",
                Some("Press ↑ or ↓ to change it".into()),
                controls,
                &theme,
            ))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;
    use crate::test_support::{memory_core, start, wait_for_counter};

    #[gpui::test]
    async fn two_counters_on_one_store_show_the_same_value(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let first = cx.add_window(|_, cx| CounterView::new(cx));
        let second = cx.add_window(|_, cx| CounterView::new(cx));
        wait_for_counter(cx, &store, 0).await;

        let mut first_cx = VisualTestContext::from_window(first.into(), cx);
        let plus = first_cx.debug_bounds("increment").unwrap();
        first_cx.simulate_click(plus.center(), Modifiers::none());
        wait_for_counter(cx, &store, 1).await;

        for window in [first, second] {
            let view = window.root(cx).unwrap();
            view.read_with(cx, |view, cx| assert_eq!(view.value_label(cx), "1"));
        }
    }
}
