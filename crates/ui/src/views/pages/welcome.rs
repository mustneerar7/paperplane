//! What the window shows until an account is signed in: at first the flock, whose leading plane
//! lands as the logo, and then the rest, which fades in under it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AppContext, Bounds, Context, Div, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, div, px,
};

use crate::store::{AppStore, LoginState};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, IconName, heading, icon};
use crate::views::flock::{FINISHED, Flock, LANDED, Paper};
use crate::views::layout::{h_flex, v_flex};
use crate::views::sign_in::styled_sign_in;
use crate::window::{TITLE_BAR_HEIGHT, moves_window};

const LOGO_SIZE: Pixels = px(72.);

const LEGAL_LINKS: [(&str, &str, &str); 2] = [
    (
        "privacy-policy",
        "Privacy Policy",
        "https://mustneerahmad.com/paperplane/privacy",
    ),
    (
        "license",
        "License",
        "https://github.com/mustneerar7/paperplane/blob/main/LICENSE",
    ),
];

/// When the heading starts to fade in, in seconds, how much later each thing under it does, and
/// how long each takes.
const FIRST_FADE: f32 = LANDED - 0.1;
const NEXT_FADE: f32 = 0.18;
const FADE: f32 = 0.7;
const END: f32 = FIRST_FADE + 2. * NEXT_FADE + FADE;

pub(crate) struct WelcomePage {
    intro: Intro,
    _store: Subscription,
}

enum Intro {
    /// The flock is being made up.
    Waiting(#[expect(dead_code, reason = "dropping it would stop it")] Task<()>),
    Playing {
        flock: Rc<Flock>,
        /// When its first frame was drawn.
        started: Option<Instant>,
    },
    Over,
}

impl WelcomePage {
    pub(crate) fn new(with_intro: bool, window: &Window, cx: &mut Context<Self>) -> Self {
        let intro = if with_intro && !cx.reduce_motion() {
            let view = window.viewport_size();
            let aspect = view.width / view.height;
            let flock = cx.background_spawn(async move { Flock::new(aspect) });
            Intro::Waiting(cx.spawn(async move |this, cx| {
                let flock = Rc::new(flock.await);
                let _ = this.update(cx, |this, cx| {
                    if matches!(this.intro, Intro::Waiting(_)) {
                        this.intro = Intro::Playing {
                            flock,
                            started: None,
                        };
                        cx.notify();
                    }
                });
            }))
        } else {
            Intro::Over
        };
        Self {
            intro,
            _store: cx.observe(&AppStore::global(cx), |_, _, cx| cx.notify()),
        }
    }

    /// The flock, and how long it has been flying, while it is.
    fn playing(&mut self, window: &Window, cx: &Context<Self>) -> Option<(Rc<Flock>, f32)> {
        let Intro::Playing { flock, started } = &mut self.intro else {
            return None;
        };
        let now = cx.background_executor().now();
        let elapsed = (now - *started.get_or_insert(now)).as_secs_f32();
        if elapsed >= END {
            self.intro = Intro::Over;
            return None;
        }
        window.request_animation_frame();
        Some((flock.clone(), elapsed))
    }
}

/// How much of the thing that is `nth` to fade in shows.
fn shown(elapsed: f32, nth: f32) -> f32 {
    let start = FIRST_FADE + nth * NEXT_FADE;
    gpui::ease_in_out(((elapsed - start) / FADE).clamp(0., 1.))
}

fn legal_links(theme: &Theme) -> Div {
    let text = theme.text;
    h_flex()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .pb_6()
        .justify_center()
        .gap_5()
        .text_xs()
        .text_color(theme.text_muted)
        .children(LEGAL_LINKS.map(|(id, label, url)| {
            div()
                .id(id)
                .debug_selector(|| id.to_owned())
                .cursor_pointer()
                .hover(move |style| style.text_color(text))
                .on_click(move |_, _, cx| cx.open_url(url))
                .child(label)
        }))
}

impl Render for WelcomePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let playing = self.playing(window, cx);
        let elapsed = match (&self.intro, &playing) {
            (_, Some((_, elapsed))) => *elapsed,
            (Intro::Over, _) => END,
            _ => 0.,
        };
        let store = AppStore::global(cx);
        let store = store.read(cx);
        let offers_button = store.gmail_configured() && store.login_state() == &LoginState::Idle;

        let large = |button: Button| button.size(ButtonSize::Large).pill();
        let sign_in = v_flex()
            // Keeps the rest in place while the button makes way for how the sign-in is going.
            .min_h(px(96.))
            .max_w(px(400.))
            .items_center()
            .gap_3()
            .text_center()
            .child(styled_sign_in("sign-in", None, large, cx).items_center())
            .children(offers_button.then(|| {
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("Log in to Google to continue")
            }));

        // The leading plane flies to wherever the logo is laid out, which is known by the time
        // the flock is painted.
        let place = Rc::new(Cell::new(Bounds::default()));
        let logo = div().size(LOGO_SIZE).child(if elapsed < FINISHED {
            let place = place.clone();
            canvas(move |bounds, _, _| place.set(bounds), |_, (), _, _| ())
                .size_full()
                .into_any_element()
        } else {
            icon(IconName::PaperPlaneTiltFill, LOGO_SIZE, theme.text).into_any_element()
        });
        let flock = playing.filter(|_| elapsed < FINISHED).map(|(flock, _)| {
            let paper = Paper::of(&theme);
            canvas(
                |_, _, _| (),
                move |page, (), window, _| flock.paint(elapsed, page, place.get(), &paper, window),
            )
            .absolute()
            .inset_0()
        });
        // Over the page, so that nothing on it is clicked before it shows.
        let skip = (elapsed < FIRST_FADE + 2. * NEXT_FADE).then(|| {
            div()
                .id("welcome-intro")
                .debug_selector(|| "welcome-intro".to_owned())
                .absolute()
                .inset_0()
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.intro = Intro::Over;
                    cx.notify();
                }))
        });

        v_flex()
            .relative()
            .size_full()
            .items_center()
            .justify_center()
            .children(flock)
            .child(logo)
            .child(
                heading("Welcome to Paperplane")
                    .pt_5()
                    .text_3xl()
                    .opacity(shown(elapsed, 0.)),
            )
            .child(
                div()
                    .pt_2()
                    .pb_8()
                    .text_color(theme.text_muted)
                    .opacity(shown(elapsed, 1.))
                    .child("The minimal email space"),
            )
            .child(sign_in.opacity(shown(elapsed, 2.)))
            .child(legal_links(&theme).opacity(shown(elapsed, 2.)))
            .children(skip)
            .child(
                moves_window(div(), cx)
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(TITLE_BAR_HEIGHT),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{Entity, TestAppContext, VisualTestContext};
    use paperplane_core::CoreError;
    use paperplane_core::test_support::FakeAuthProvider;

    use super::*;
    use crate::store::Loadable;
    use crate::test_support::{
        access_grant, click, core_with_provider, login_outcome, memory_core, start, wait_for_url,
    };
    use crate::views::RootView;

    fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        cx.run_until_parked();
        cx.debug_bounds(selector).is_some()
    }

    /// Clicks the intro away, as nothing under it can be clicked until then.
    fn skip_intro(cx: &mut VisualTestContext) {
        click(cx, "welcome-intro");
        assert!(!shows(cx, "welcome-intro"));
    }

    async fn wait_for_accounts(cx: &mut TestAppContext, store: &Entity<AppStore>, n: usize) {
        cx.condition(
            store,
            |store, _| matches!(store.accounts_state(), Loadable::Ready(a) if a.len() == n),
        )
        .await;
    }

    #[gpui::test]
    async fn signing_in_opens_the_mail_and_signing_out_comes_back(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        provider.expect_refresh(Ok(access_grant()));
        let finish = provider.expect_login();
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_accounts(cx, &store, 0).await;
        assert!(!shows(cx, "compose"), "there is no sidebar");
        skip_intro(cx);

        click(cx, "sign-in");
        assert!(shows(cx, "sign-in-cancel"));
        wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;
        finish
            .send(Ok(login_outcome("ada@example.com")))
            .ok()
            .unwrap();
        wait_for_accounts(cx, &store, 1).await;
        cx.condition(&store, |store, _| store.login_state() == &LoginState::Idle)
            .await;
        assert!(shows(cx, "compose"));
        assert!(!shows(cx, "sign-in"));

        store.update(cx, |store, cx| {
            let id = store.selected_account().unwrap().id;
            store.sign_out(id, cx);
        });
        wait_for_accounts(cx, &store, 0).await;
        assert!(shows(cx, "sign-in"));
        assert!(!shows(cx, "compose"));
        assert!(!shows(cx, "welcome-intro"), "it plays only once");
    }

    #[gpui::test]
    async fn a_failed_sign_in_can_be_tried_again(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let finish = provider.expect_login();
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_accounts(cx, &store, 0).await;
        skip_intro(cx);

        click(cx, "sign-in");
        wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;
        finish
            .send(Err(CoreError::Network("offline".to_owned())))
            .ok()
            .unwrap();
        cx.condition(&store, |store, _| {
            matches!(store.login_state(), LoginState::Failed(_))
        })
        .await;
        let _finish = provider.expect_login();
        click(cx, "sign-in");
        assert!(shows(cx, "sign-in-cancel"));
        click(cx, "sign-in-cancel");
        assert!(shows(cx, "sign-in"));
    }

    #[gpui::test]
    async fn without_a_provider_there_is_no_sign_in_button(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_accounts(cx, &store, 0).await;
        assert!(!shows(cx, "sign-in"));
        assert!(!shows(cx, "compose"));
    }

    #[gpui::test]
    async fn the_intro_plays_through_and_makes_way_for_the_button(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let _finish = provider.expect_login();
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_accounts(cx, &store, 0).await;
        assert!(shows(cx, "welcome-intro"));

        let mut frames = 0;
        while shows(cx, "welcome-intro") {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            frames += 1;
            assert!(frames < 100, "it never ended");
        }
        assert!(frames > 40, "it was cut short");
        click(cx, "sign-in");
        assert!(shows(cx, "sign-in-cancel"));
    }

    #[gpui::test]
    async fn the_legal_links_open_their_pages(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_accounts(cx, &store, 0).await;
        skip_intro(cx);

        for (id, _, url) in LEGAL_LINKS {
            click(cx, id);
            wait_for_url(cx, url).await;
        }
    }

    #[gpui::test]
    async fn with_less_motion_there_is_no_intro(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_provider();
        let store = start(cx, core);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_accounts(cx, &store, 0).await;
        assert!(shows(cx, "sign-in"));
        assert!(!shows(cx, "welcome-intro"));
    }
}
