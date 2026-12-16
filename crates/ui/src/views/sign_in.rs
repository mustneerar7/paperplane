//! Signing in with Google: the button, then how the sign-in is going.

use gpui::{App, Div, ParentElement, Styled, div};

use crate::store::{AppStore, LoginState};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, ButtonVariant, IconName};
use crate::views::layout::{h_flex, v_flex};

pub(crate) const NOT_CONFIGURED: &str = "Gmail sign-in is not set up. Put google-client.toml \
    in Paperplane's config folder; the readme says how.";

/// `email` is the account to sign in again, or `None` for a new one. Several of these can be
/// on screen, so each names its button with its own `id`.
pub(crate) fn sign_in(id: &str, email: Option<&str>, cx: &App) -> Div {
    styled_sign_in(id, email, |button| button, cx)
}

/// `sign_in` with a button that looks different.
pub(crate) fn styled_sign_in(
    id: &str,
    email: Option<&str>,
    style: impl Fn(Button) -> Button,
    cx: &App,
) -> Div {
    let theme = Theme::get(cx);
    let store = AppStore::global(cx);
    let store = store.read(cx);
    let area = v_flex().gap_2().text_sm();
    if !store.gmail_configured() {
        return area.text_color(theme.text_muted).child(NOT_CONFIGURED);
    }

    let start = |label: &'static str| {
        let email = email.map(str::to_owned);
        let button = Button::new(id.to_owned())
            .label(label)
            .variant(ButtonVariant::Primary)
            .on_click(move |_, _, cx| {
                let email = email.clone();
                AppStore::global(cx).update(cx, |store, cx| store.start_login(email, cx));
            });
        style(button)
    };
    match store.login_state() {
        LoginState::Idle if email.is_some() => area.child(start("Sign in again")),
        LoginState::Idle => area.child(start("Sign in with Google").icon(IconName::Google)),
        LoginState::WaitingForBrowser => area.child(
            h_flex().gap_2().child("Continue in your browser…").child(
                Button::new(format!("{id}-cancel"))
                    .label("Cancel")
                    .size(ButtonSize::Small)
                    .on_click(|_, _, cx| {
                        AppStore::global(cx).update(cx, |store, cx| store.cancel_login(cx));
                    }),
            ),
        ),
        LoginState::Failed(message) => area
            .child(
                div()
                    .max_w_full()
                    .text_color(theme.attention)
                    .child(message.clone()),
            )
            .child(start("Try again")),
    }
}
