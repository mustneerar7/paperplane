//! The Accounts page of Settings: who is signed in, and signing in and out.

use gpui::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px,
};
use paperplane_core::{Account, AccountStatus};

use super::section;
use crate::store::{AppStore, LoginState};
use crate::theme::Theme;
use crate::views::account_menu::account_lines;
use crate::views::components::{Button, ButtonSize, avatar};
use crate::views::layout::{h_flex, v_flex};
use crate::views::sign_in::sign_in;

fn account(account: &Account, theme: &Theme, cx: &App) -> AnyElement {
    let id = account.id;
    let (title, subtitle) = account_lines(account);
    let lines = v_flex()
        .flex_1()
        .min_w_0()
        .text_size(px(13.))
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .children(subtitle.map(|email| {
            div()
                .truncate()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(email))
        }));
    let sign_out = Button::new(format!("settings-sign-out-{}", id.get()))
        .label("Sign out")
        .size(ButtonSize::Small)
        .on_click(move |_, _, cx| {
            AppStore::global(cx).update(cx, |store, cx| store.sign_out(id, cx));
        });
    let again = (account.status == AccountStatus::NeedsReauth).then(|| {
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.attention)
                    .child("Google signed this account out."),
            )
            .child(
                sign_in(
                    &format!("settings-sign-in-again-{}", id.get()),
                    Some(&account.email),
                    cx,
                )
                .items_start(),
            )
    });
    v_flex()
        .px_1()
        .py_1p5()
        .gap_2()
        .child(
            h_flex()
                .gap_2p5()
                .child(avatar(account, px(28.)))
                .child(lines)
                .child(sign_out),
        )
        .children(again)
        .into_any_element()
}

pub(super) fn page(theme: &Theme, cx: &App) -> Vec<AnyElement> {
    let store = AppStore::global(cx);
    let store = store.read(cx);
    let accounts = store.accounts();
    let signed_in = if accounts.is_empty() {
        vec![
            div()
                .px_1()
                .text_color(theme.text_muted)
                .child("Nobody is signed in.")
                .into_any_element(),
        ]
    } else {
        accounts.iter().map(|a| account(a, theme, cx)).collect()
    };
    // While an account is signing in again, a second sign-in would show the same progress.
    let signing_in_again = store.login_state() != &LoginState::Idle
        && accounts
            .iter()
            .any(|a| a.status == AccountStatus::NeedsReauth);
    let add = (!signing_in_again).then(|| {
        section("Add an account", theme)
            .child(sign_in("settings-sign-in", None, cx).px_1().items_start())
            .into_any_element()
    });
    let mut sections = vec![
        section("Signed in", theme)
            .children(signed_in)
            .into_any_element(),
    ];
    sections.extend(add);
    sections
}
