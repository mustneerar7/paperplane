//! The accounts view: signed-in accounts, and Gmail sign-in.

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, px,
};
use paperplane_core::{Account, AccountStatus};

use crate::actions::{CancelSignIn, SignIn};
use crate::store::{AppStore, Loadable, LoginState};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, ButtonVariant, avatar, card, card_row};
use crate::views::layout::{h_flex, v_flex};

pub(crate) const NOT_CONFIGURED: &str = "Gmail sign-in is not set up. Put google-client.toml \
    in Paperplane's config folder; the readme says how.";

pub(crate) const NEEDS_REAUTH: &str = "Google signed this account out.";

/// The card's lines: the name in bold, then the email. Without a name, the email alone.
pub(crate) fn card_lines(account: &Account) -> (String, Option<String>) {
    match account.display_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => (name.to_owned(), Some(account.email.clone())),
        _ => (account.email.clone(), None),
    }
}

pub(crate) struct AccountsView {
    store: Entity<AppStore>,
    _subscriptions: Vec<Subscription>,
}

impl AccountsView {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let observe = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            _subscriptions: vec![observe],
        }
    }

    // What the sign-in area says; tests read it to see what the user sees.
    pub(crate) fn login_label(&self, cx: &App) -> SharedString {
        let store = self.store.read(cx);
        if !store.gmail_configured() {
            return NOT_CONFIGURED.into();
        }
        match store.login_state() {
            LoginState::Idle => "Sign in with Google".into(),
            LoginState::WaitingForBrowser => "Continue in your browser…".into(),
            LoginState::Failed(message) => message.clone().into(),
        }
    }

    fn account_card(&self, account: &Account, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = account.id;
        let (title, subtitle) = card_lines(account);
        let email = account.email.clone();

        let main = card_row(
            avatar(account, px(32.)),
            title,
            subtitle.map(SharedString::from),
            Button::new(format!("sign-out-{}", id.get()))
                .label("Sign out")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |store, cx| store.sign_out(id, cx));
                })),
            theme,
        );

        // Signed out by Google: a strip along the bottom says so and offers the way back.
        let reauth = (account.status == AccountStatus::NeedsReauth).then(|| {
            h_flex()
                .gap_3()
                .px_4()
                .py_2()
                .border_t_1()
                .border_color(theme.divider)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_xs()
                        .text_color(theme.attention)
                        .child(NEEDS_REAUTH),
                )
                .child(
                    Button::new(format!("sign-in-again-{}", id.get()))
                        .label("Sign in again")
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Small)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let hint = Some(email.clone());
                            this.store
                                .update(cx, |store, cx| store.start_login(hint, cx));
                        })),
                )
        });

        card(theme).child(main).children(reauth).into_any_element()
    }

    /// Whether the sign-in button shows: only until an account is signed in. Adding
    /// another account goes through the menu.
    fn offers_sign_in(&self, cx: &App) -> bool {
        match self.store.read(cx).accounts_state() {
            Loadable::Ready(accounts) => accounts.is_empty(),
            Loadable::Failed(_) => true,
            // Not yet known: showing it could flash a button that then goes away.
            Loadable::Loading => false,
        }
    }

    fn login_area(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let label = self.login_label(cx);
        let store = self.store.read(cx);
        if !store.gmail_configured() {
            return Some(
                div()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(label)
                    .into_any_element(),
            );
        }
        let area = match store.login_state() {
            LoginState::Idle if !self.offers_sign_in(cx) => return None,
            LoginState::Idle => Button::new("sign-in")
                .label(label)
                .variant(ButtonVariant::Primary)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(SignIn), cx))
                .into_any_element(),
            LoginState::WaitingForBrowser => h_flex()
                .gap_2()
                .child(label)
                .child(
                    Button::new("cancel-sign-in")
                        .label("Cancel")
                        .variant(ButtonVariant::Ghost)
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(CancelSignIn), cx)
                        }),
                )
                .into_any_element(),
            LoginState::Failed(_) => h_flex()
                .gap_2()
                .child(div().text_color(theme.attention).child(label))
                .child(
                    Button::new("retry-sign-in")
                        .label("Try again")
                        .variant(ButtonVariant::Primary)
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(SignIn), cx)),
                )
                .into_any_element(),
        };
        Some(area)
    }
}

impl Render for AccountsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let accounts = match self.store.read(cx).accounts_state() {
            Loadable::Ready(accounts) => accounts.clone(),
            Loadable::Loading | Loadable::Failed(_) => Vec::new(),
        };
        let rows: Vec<AnyElement> = accounts
            .iter()
            .map(|account| self.account_card(account, &theme, cx))
            .collect();

        v_flex()
            .items_start()
            .gap_3()
            .children(rows)
            .children(self.login_area(&theme, cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use paperplane_core::test_support::FakeAuthProvider;

    use super::*;
    use crate::test_support::{core_with_provider, login_outcome, memory_core, start};

    #[gpui::test]
    async fn clicking_sign_in_opens_the_browser_and_lists_the_account(cx: &mut TestAppContext) {
        let (core, provider) = core_with_provider();
        let finish = provider.expect_login();
        let store = start(cx, core);
        let window = cx.add_window(|_, cx| AccountsView::new(cx));
        let view = window.root(cx).unwrap();
        cx.condition(&store, |store, _| {
            matches!(store.accounts_state(), Loadable::Ready(_))
        })
        .await;

        let mut window_cx = VisualTestContext::from_window(window.into(), cx);
        window_cx.run_until_parked();
        let sign_in = window_cx.debug_bounds("sign-in").unwrap();
        window_cx.simulate_click(sign_in.center(), Modifiers::none());
        view.read_with(cx, |view, cx| {
            assert_eq!(view.login_label(cx), "Continue in your browser…");
        });

        crate::test_support::wait_for_url(cx, FakeAuthProvider::LOGIN_URL).await;
        finish
            .send(Ok(login_outcome("ada@example.com")))
            .ok()
            .unwrap();
        cx.condition(
            &store,
            |store, _| matches!(store.accounts_state(), Loadable::Ready(a) if a.len() == 1),
        )
        .await;
        // Signed in, so the button is gone.
        window_cx.run_until_parked();
        assert!(window_cx.debug_bounds("sign-in").is_none());
    }

    #[test]
    fn a_card_shows_the_name_then_the_email() {
        let mut account = crate::test_support::account("ada@example.com");
        account.display_name = Some("Ada Lovelace".to_owned());
        assert_eq!(
            card_lines(&account),
            (
                "Ada Lovelace".to_owned(),
                Some("ada@example.com".to_owned())
            )
        );
        account.display_name = Some(" ".to_owned());
        assert_eq!(card_lines(&account), ("ada@example.com".to_owned(), None));
    }

    #[gpui::test]
    async fn without_a_provider_it_says_how_to_set_one_up(cx: &mut TestAppContext) {
        start(cx, memory_core());
        let window = cx.add_window(|_, cx| AccountsView::new(cx));
        let view = window.root(cx).unwrap();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.login_label(cx), NOT_CONFIGURED)
        });
    }
}
