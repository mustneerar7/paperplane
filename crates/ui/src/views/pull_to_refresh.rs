use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, Context, DispatchPhase, Entity, HitboxBehavior, InteractiveElement,
    IntoElement, ParentElement, Pixels, ScrollEvent, Styled, Subscription, Task, TouchPhase,
    Transformation, Window, canvas, div, percentage, px,
};

use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{IconName, icon};
use crate::views::layout::v_flex;

const MAX_HEIGHT: Pixels = px(120.);
const TRIGGER_HEIGHT: Pixels = px(48.);
const REFRESHING_HEIGHT: Pixels = px(40.);
/// How much of the fingers' movement the page follows, before it starts to resist.
const FOLLOW: f32 = 0.55;

const SETTLE: Duration = Duration::from_millis(200);
/// A check for mail is often too quick to be seen.
const MIN_REFRESH: Duration = Duration::from_millis(600);

/// The space pulled open above a page, and the check for new mail it starts.
pub(crate) struct PullToRefresh {
    store: Entity<AppStore>,
    /// Whether the fingers now on the trackpad came down while the page was at its top. A
    /// swipe from further down, and the glide after it, only scroll.
    from_top: bool,
    height: Pixels,
    stage: Stage,
    settling: Option<Settling>,
    min_refresh: Option<Task<()>>,
    _subscription: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Pulling,
    Refreshing,
    Done,
}

struct Settling {
    from: Pixels,
    to: Pixels,
    start: Instant,
}

impl PullToRefresh {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let subscription = cx.observe(&store, |this, _, cx| this.finish_if_done(cx));
        Self {
            store,
            from_top: false,
            height: px(0.),
            stage: Stage::Pulling,
            settling: None,
            min_refresh: None,
            _subscription: subscription,
        }
    }

    /// Whether the page is moving up or down because of a pull.
    pub(crate) fn is_moving(&self) -> bool {
        self.settling.is_some() || self.is_pulled()
    }

    fn is_pulled(&self) -> bool {
        self.stage == Stage::Pulling && self.height > px(0.)
    }

    /// Returns whether the event was part of a pull, and must not scroll the page.
    fn on_scroll(&mut self, event: &ScrollEvent, at_top: bool, cx: &mut Context<Self>) -> bool {
        match event.touch_phase {
            TouchPhase::Started => self.from_top = at_top,
            TouchPhase::Moved => {}
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.from_top = false;
                if self.is_pulled() && self.settling.is_none() {
                    let refresh =
                        event.touch_phase == TouchPhase::Ended && self.height >= TRIGGER_HEIGHT;
                    self.release(refresh, cx);
                }
                return false;
            }
        }
        if !self.from_top || !event.delta.precise() || self.stage == Stage::Refreshing {
            return false;
        }
        let delta = event.delta.pixel_delta(px(1.));
        let starts = at_top && delta.y > px(0.) && delta.y > delta.x.abs();
        if !self.is_pulled() && !starts {
            return false;
        }
        let resistance = (1. - self.height / MAX_HEIGHT).powi(2);
        self.height = (self.height + delta.y * FOLLOW * resistance).clamp(px(0.), MAX_HEIGHT);
        self.stage = Stage::Pulling;
        self.settling = None;
        cx.notify();
        true
    }

    fn release(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if !refresh {
            self.settle(px(0.), cx);
            return;
        }
        self.stage = Stage::Refreshing;
        self.settle(REFRESHING_HEIGHT, cx);
        self.store.read(cx).refresh();
        self.min_refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MIN_REFRESH).await;
            let _ = this.update(cx, |this, cx| {
                this.min_refresh = None;
                this.finish_if_done(cx);
            });
        }));
    }

    fn finish_if_done(&mut self, cx: &mut Context<Self>) {
        let refreshing = self.stage == Stage::Refreshing;
        if refreshing && self.min_refresh.is_none() && !self.store.read(cx).is_syncing() {
            self.stage = Stage::Done;
            self.settle(px(0.), cx);
        }
    }

    fn settle(&mut self, to: Pixels, cx: &mut Context<Self>) {
        self.settling = Some(Settling {
            from: self.height,
            to,
            start: cx.background_executor().now(),
        });
        cx.notify();
    }

    fn step_settling(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(Settling { from, to, start }) = self.settling else {
            return;
        };
        let elapsed = cx.background_executor().now() - start;
        if elapsed >= SETTLE || cx.reduce_motion() {
            self.settling = None;
            self.height = to;
            return;
        }
        let time = elapsed.as_secs_f32() / SETTLE.as_secs_f32();
        self.height = from + (to - from) * gpui::ease_in_out(time);
        window.request_animation_frame();
    }

    fn indicator(&self, theme: &Theme) -> impl IntoElement + use<> {
        let armed = self.stage != Stage::Pulling || self.height >= TRIGGER_HEIGHT;
        let color = if armed { theme.text } else { theme.text_muted };
        let arrow = icon(IconName::ArrowClockwise, px(18.), color);
        let arrow = if self.stage == Stage::Pulling {
            let turn = percentage(self.height / MAX_HEIGHT);
            arrow
                .with_transformation(Transformation::rotate(turn))
                .into_any_element()
        } else {
            let spin = Animation::new(Duration::from_millis(800)).repeat();
            arrow
                .with_animation("refresh-spin", spin, |arrow, turn| {
                    arrow.with_transformation(Transformation::rotate(percentage(turn)))
                })
                .into_any_element()
        };
        div()
            .debug_selector(|| "refresh-indicator".to_owned())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w_full()
            .h(self.height)
            .overflow_hidden()
            .opacity((self.height / REFRESHING_HEIGHT).min(1.))
            .child(arrow)
    }
}

/// `page`, which can be pulled down while `at_top` to check for new mail.
pub(crate) fn pull_to_refresh(
    state: &Entity<PullToRefresh>,
    at_top: impl Fn() -> bool + 'static,
    page: impl IntoElement,
    window: &mut Window,
    cx: &mut gpui::App,
) -> gpui::Div {
    let theme = *Theme::get(cx);
    let indicator = state.update(cx, |state, cx| {
        state.step_settling(window, cx);
        (state.height > px(0.)).then(|| state.indicator(&theme))
    });
    let state = state.clone();
    // Sees each event before the page does, so that a pull never scrolls the page as well.
    let listener = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                let is_pulled = state.read(cx).is_pulled();
                if phase == DispatchPhase::Capture
                    && (is_pulled || hitbox.should_handle_scroll(window))
                    && state.update(cx, |state, cx| state.on_scroll(event, at_top(), cx))
                {
                    cx.stop_propagation();
                }
            });
        },
    );
    v_flex()
        .relative()
        .flex_1()
        .min_h_0()
        .child(listener.absolute().size_full())
        .children(indicator)
        .child(page)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{ScrollDelta, TestAppContext, VisualTestContext, point};
    use paperplane_core::test_support::{FakeMailProvider, MailCall};

    use super::*;
    use crate::test_support::{
        core_with_mail, finish_animations, inbox_message, start, wait_for_threads,
    };
    use crate::views::RootView;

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
        cx.condition(&store, |store, _| !store.is_syncing()).await;
        cx.run_until_parked();
        provider.take_calls();
        (store, provider, cx)
    }

    fn swipe(cx: &mut VisualTestContext, touch_phase: TouchPhase, y: f32) {
        let position = cx.debug_bounds("threads").unwrap().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(y))),
            touch_phase,
            ..Default::default()
        });
        cx.run_until_parked();
    }

    fn pull(cx: &mut VisualTestContext, steps: usize) {
        swipe(cx, TouchPhase::Started, 0.);
        for _ in 0..steps {
            swipe(cx, TouchPhase::Moved, 20.);
        }
    }

    fn list_top(cx: &mut VisualTestContext) -> Pixels {
        cx.debug_bounds("threads").unwrap().top()
    }

    fn checks(provider: &FakeMailProvider) -> usize {
        let calls = provider.take_calls().into_iter();
        calls
            .filter(|call| matches!(call, MailCall::ChangesSince(_)))
            .count()
    }

    #[gpui::test]
    async fn pulling_down_and_letting_go_checks_for_mail(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 90).await;
        let top = list_top(cx);
        pull(cx, 10);
        assert!(list_top(cx) >= top + TRIGGER_HEIGHT);
        assert_eq!(checks(&provider), 0, "nothing happens before letting go");

        swipe(cx, TouchPhase::Ended, 0.);
        let deadline = Instant::now() + Duration::from_secs(5);
        while checks(&provider) == 0 {
            assert!(Instant::now() < deadline, "mail was never checked");
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.run_until_parked();
        cx.condition(&store, |store, _| !store.is_syncing()).await;
        cx.executor().advance_clock(SETTLE);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert_eq!(list_top(cx), top + REFRESHING_HEIGHT, "it can be seen");

        finish_animations(cx);
        finish_animations(cx);
        assert_eq!(list_top(cx), top);
        assert!(cx.debug_bounds("refresh-indicator").is_none());
    }

    #[gpui::test]
    async fn a_short_or_taken_back_pull_does_nothing(cx: &mut TestAppContext) {
        let (_store, provider, cx) = inbox(cx, 90).await;
        let top = list_top(cx);
        let row = cx.debug_bounds("thread-90").map(|row| row.top());
        pull(cx, 3);
        assert!(list_top(cx) > top);
        swipe(cx, TouchPhase::Ended, 0.);
        finish_animations(cx);
        assert_eq!(list_top(cx), top);

        pull(cx, 10);
        swipe(cx, TouchPhase::Moved, -400.);
        swipe(cx, TouchPhase::Ended, 0.);
        finish_animations(cx);
        assert_eq!(list_top(cx), top);
        assert_eq!(cx.debug_bounds("thread-90").map(|row| row.top()), row);
        assert_eq!(checks(&provider), 0);
    }

    #[gpui::test]
    async fn a_swipe_from_further_down_only_scrolls(cx: &mut TestAppContext) {
        let (_store, provider, cx) = inbox(cx, 90).await;
        let top = list_top(cx);
        swipe(cx, TouchPhase::Started, 0.);
        swipe(cx, TouchPhase::Moved, -300.);
        swipe(cx, TouchPhase::Ended, 0.);

        pull(cx, 40);
        assert_eq!(list_top(cx), top);
        swipe(cx, TouchPhase::Ended, 0.);
        // The glide after the fingers are lifted.
        for _ in 0..20 {
            swipe(cx, TouchPhase::Moved, 20.);
        }
        assert_eq!(list_top(cx), top);
        assert_eq!(checks(&provider), 0);
    }
}
