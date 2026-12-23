use std::time::{Duration, Instant};

use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render,
    ScrollEvent, ScrollHandle, SharedString, Styled, Task, TouchPhase, Window, div, font, px,
};

use super::heading::{HEADING_SIZE, heading};
use crate::theme::{HEADING_FONT, Theme};
use crate::window::{TITLE_BAR_HEIGHT, controls_width, is_windows, moves_window};

const SMALL_SIZE: Pixels = px(13.);
const LINE_HEIGHT: f32 = 1.6;
const MARGIN: Pixels = px(32.);
const BELOW: Pixels = px(20.);
const BESIDE_BUTTONS: Pixels = px(88.);

const SCROLL_END: Duration = Duration::from_millis(120);
const SETTLE: Duration = Duration::from_millis(200);

/// A window's title, which shrinks into the title bar as the page scrolls and stays there.
///
/// It lies over the page. The page tracks `scroll`, sends its scroll events to `on_scroll`
/// and leaves `full_height` free at its top.
pub(crate) struct CollapsingTitle {
    pub(crate) text: SharedString,
    scroll: ScrollHandle,
    touching: bool,
    settling: Option<Settling>,
    settle_soon: Task<()>,
}

struct Settling {
    from: Pixels,
    to: Pixels,
    start: Instant,
}

impl CollapsingTitle {
    pub(crate) fn new(text: SharedString, scroll: ScrollHandle) -> Self {
        Self {
            text,
            scroll,
            touching: false,
            settling: None,
            settle_soon: Task::ready(()),
        }
    }

    pub(crate) fn full_height(&self, window: &Window) -> Pixels {
        let size = HEADING_SIZE.to_pixels(window.rem_size());
        let lines = if self.second_line(window).is_some() {
            2.
        } else {
            1.
        };
        TITLE_BAR_HEIGHT + size * LINE_HEIGHT * lines + BELOW
    }

    fn second_line(&self, window: &Window) -> Option<usize> {
        let mut font = font(HEADING_FONT);
        font.weight = FontWeight::SEMIBOLD;
        let size = HEADING_SIZE.to_pixels(window.rem_size());
        let width = window.viewport_size().width - MARGIN * 2.;
        window
            .text_system()
            .line_wrapper(font, size)
            .wrap_line(
                &[gpui::LineFragment::text(&self.text)],
                width,
                Default::default(),
            )
            .next()
            .map(|boundary| boundary.ix)
    }

    fn distance(&self, window: &Window) -> Pixels {
        self.full_height(window) - TITLE_BAR_HEIGHT
    }

    fn scrolled(&self) -> Pixels {
        // Past either end until the page is next drawn.
        (-self.scroll.offset().y).clamp(px(0.), self.scroll.max_offset().y)
    }

    fn scroll_to(&self, scrolled: Pixels) {
        let x = self.scroll.offset().x;
        self.scroll.set_offset(Point { x, y: -scrolled });
    }

    pub(crate) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settling = None;
        match event.touch_phase {
            TouchPhase::Started => self.touching = true,
            TouchPhase::Ended | TouchPhase::Cancelled => self.touching = false,
            // Also what a wheel and the glide after a swipe send.
            TouchPhase::Moved => {}
        }
        if self.touching {
            self.settle_soon = Task::ready(());
            return;
        }
        // One notch of a wheel may not get halfway, and must not be undone.
        let wheel_down =
            (!event.delta.precise()).then(|| event.delta.pixel_delta(px(1.)).y < px(0.));
        self.settle_soon = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SCROLL_END).await;
            let _ = this.update_in(cx, |this, window, cx| this.settle(wheel_down, window, cx));
        });
    }

    fn settle(&mut self, wheel_down: Option<bool>, window: &Window, cx: &mut Context<Self>) {
        let (from, distance) = (self.scrolled(), self.distance(window));
        // A page that barely scrolls stays where it is, or its end could not be read.
        let in_between = from > px(0.) && from < distance;
        if !in_between || self.scroll.max_offset().y < distance {
            return;
        }
        let collapse = wheel_down.unwrap_or(from > distance / 2.);
        self.settling = Some(Settling {
            from,
            to: if collapse { distance } else { px(0.) },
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
            self.scroll_to(to);
            return;
        }
        let time = elapsed.as_secs_f32() / SETTLE.as_secs_f32();
        self.scroll_to(between(from, to, gpui::ease_in_out(time)));
        window.request_animation_frame();
    }
}

fn between(from: Pixels, to: Pixels, progress: f32) -> Pixels {
    from + (to - from) * progress
}

impl Render for CollapsingTitle {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.step_settling(window, cx);
        let theme = *Theme::get(cx);
        let distance = self.distance(window);
        let progress = (self.scrolled() / distance).min(1.);

        let size = HEADING_SIZE.to_pixels(window.rem_size());
        let size = between(size, SMALL_SIZE, progress);
        let line_height = size * LINE_HEIGHT;
        let top = between(
            TITLE_BAR_HEIGHT,
            (TITLE_BAR_HEIGHT - line_height) / 2.,
            progress,
        );
        // Moves aside sooner than up, so it never runs into the close buttons.
        let aside = 1. - (1. - progress).powi(2);
        let left = if window.is_fullscreen() || is_windows(cx) {
            MARGIN
        } else {
            between(MARGIN, BESIDE_BUTTONS, aside)
        };
        let right = MARGIN + controls_width(window, cx) * aside;

        let line = |text: SharedString| {
            heading(text)
                .text_size(size)
                .line_height(line_height)
                .truncate()
        };
        let title = div().absolute().top(top).left(left).right(right);
        let title = match self.second_line(window) {
            // The whole title fades in over its first line while the second fades out.
            Some(ix) if progress < 1. => {
                let (first, second) = self.text.split_at(ix);
                title
                    .child(line(first.trim_end().to_owned().into()))
                    .child(line(second.to_owned().into()).opacity((1. - progress * 2.).max(0.)))
                    .child(
                        line(self.text.clone())
                            .absolute()
                            .top_0()
                            .w_full()
                            .opacity((progress * 2. - 1.).max(0.)),
                    )
            }
            _ => title.child(line(self.text.clone())),
        };
        moves_window(div(), cx)
            .debug_selector(|| "title-bar".to_owned())
            .block_mouse_except_scroll()
            .absolute()
            .top_0()
            .w_full()
            .h(TITLE_BAR_HEIGHT + distance * (1. - progress))
            .overflow_hidden()
            .bg(theme.background)
            .child(title.debug_selector(|| "title".to_owned()))
    }
}
