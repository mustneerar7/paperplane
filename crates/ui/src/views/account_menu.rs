//! The current account at the bottom of the sidebar, with a menu to sign in and out.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, px,
};
use paperplane_core::{Account, AccountStatus};

use crate::store::{AppStore, Loadable, LoginState};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, Dropdown, IconName, avatar, icon};
use crate::views::layout::{h_flex, v_flex};
use crate::views::sign_in::sign_in;

pub(crate) fn account_menu(window: &mut Window, cx: &mut Context<Dropdown>) -> Dropdown {
    Dropdown::new("accounts", current_account, px(340.), accounts, window, cx).above()
}

/// The name, then the email. Without a name, the email alone.
fn account_lines(account: &Account) -> (String, Option<String>) {
    match account.display_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => (name.to_owned(), Some(account.email.clone())),
        _ => (account.email.clone(), None),
    }
}

fn current_account(cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let store = store.read(cx);
    let row = h_flex().h(px(32.));
    let (picture, name) = match (store.accounts_state(), store.selected_account()) {
        // Not yet known: "Sign in" would flash and go away.
        (Loadable::Loading, _) => return row.into_any_element(),
        (_, Some(account)) => (avatar(account, px(20.)), account_lines(account).0),
        (_, None) => (
            icon(IconName::UserCircle, px(20.), theme.text).into_any_element(),
            "Sign in".to_owned(),
        ),
    };
    row.gap_2()
        .px_2p5()
        .rounded(px(6.))
        .text_sm()
        .debug_selector(|| "accounts".to_owned())
        .hover(move |style| style.bg(theme.surface))
        .child(picture)
        .child(div().flex_1().min_w_0().truncate().child(name))
        .into_any_element()
}

fn accounts(cx: &mut Context<Dropdown>) -> AnyElement {
    let store = AppStore::global(cx);
    let store = store.read(cx);
    let accounts = match store.accounts_state() {
        Loadable::Ready(accounts) => accounts.clone(),
        Loadable::Loading | Loadable::Failed(_) => vec![],
    };
    // An account that needs signing in again shows the sign-in itself.
    let adding_another = store.login_state() != &LoginState::Idle
        && accounts
            .iter()
            .all(|a| a.status != AccountStatus::NeedsReauth);
    let new_account =
        (accounts.is_empty() || adding_another).then(|| sign_in("sign-in", None, cx).items_start());
    v_flex()
        .p_4()
        .gap_4()
        .children(accounts.iter().map(|account| account_entry(account, cx)))
        .children(new_account)
        .into_any_element()
}

fn account_entry(account: &Account, cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let id = account.id;
    let (title, subtitle) = account_lines(account);
    let lines = v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            div()
                .truncate()
                .text_sm()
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
    let sign_out = Button::new(format!("sign-out-{}", id.get()))
        .label("Sign out")
        .size(ButtonSize::Small)
        .on_click(cx.listener(move |menu, _, window, cx| {
            menu.close(window, cx);
            AppStore::global(cx).update(cx, |store, cx| store.sign_out(id, cx));
        }));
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
                    &format!("sign-in-again-{}", id.get()),
                    Some(&account.email),
                    cx,
                )
                .items_start(),
            )
    });
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .gap_3()
                .child(avatar(account, px(36.)))
                .child(lines)
                .child(sign_out),
        )
        .children(again)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::test_support::{account, click, core_with_mail, start};
    use crate::views::RootView;

    fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        cx.run_until_parked();
        cx.debug_bounds(selector).is_some()
    }

    #[test]
    fn an_account_shows_its_name_then_its_email() {
        let mut account = account("ada@example.com");
        account.display_name = Some("Ada Lovelace".to_owned());
        let email = "ada@example.com".to_owned();
        assert_eq!(
            account_lines(&account),
            ("Ada Lovelace".to_owned(), Some(email.clone()))
        );
        account.display_name = Some(" ".to_owned());
        assert_eq!(account_lines(&account), (email, None));
    }

    #[gpui::test]
    async fn an_account_google_signed_out_offers_to_sign_in_again(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        click(cx, "accounts");
        assert!(!shows(cx, "sign-in-again-1"));
        assert!(!shows(cx, "sign-in"));
        store.update(cx, |store, cx| {
            let id = store.selected_account().unwrap().id;
            store.apply_account_status(id, AccountStatus::NeedsReauth, cx);
        });
        assert!(shows(cx, "sign-in-again-1"));
        assert!(!shows(cx, "sign-in"));
    }
}
