//! What the window shows until an account is signed in.

use gpui::{App, IntoElement, ParentElement, Styled, div, px};

use crate::store::{AppStore, LoginState};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, IconName, heading, icon};
use crate::views::layout::v_flex;
use crate::views::sign_in::styled_sign_in;
use crate::window::{TITLE_BAR_HEIGHT, moves_window};

pub(crate) fn welcome_page(cx: &App) -> impl IntoElement + use<> {
    let theme = *Theme::get(cx);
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

    v_flex()
        .relative()
        .size_full()
        .items_center()
        .justify_center()
        .child(
            moves_window(div(), cx)
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(TITLE_BAR_HEIGHT),
        )
        .child(icon(IconName::PaperPlaneTilt, px(56.), theme.text))
        .child(heading("Welcome to Paperplane").pt_5().text_3xl())
        .child(
            div()
                .pt_2()
                .pb_8()
                .text_color(theme.text_muted)
                .child("The minimal email space"),
        )
        .child(sign_in)
}

#[cfg(test)]
mod tests {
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
    }

    #[gpui::test]
    async fn a_failed_sign_in_can_be_tried_again(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let finish = provider.expect_login();
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_accounts(cx, &store, 0).await;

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
}
