//! The current account at the bottom of the sidebar: its picture, name and email, with a menu to
//! switch to another account and to reach the accounts in Settings.

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use paperplane_core::{Account, AccountStatus};

use crate::actions::ManageAccounts;
use crate::store::{AppStore, Loadable, LoginState};
use crate::theme::Theme;
use crate::views::components::{Dropdown, IconName, avatar, icon};
use crate::views::layout::{h_flex, v_flex};
use crate::views::sign_in::sign_in;

const MAX_WIDTH: Pixels = px(360.);

pub(crate) fn account_menu(window: &mut Window, cx: &mut Context<Dropdown>) -> Dropdown {
    Dropdown::new("accounts", current_account, None, accounts, window, cx)
        .above()
        .fill()
}

/// The name, then the email. Without a name, the email alone.
pub(crate) fn account_lines(account: &Account) -> (String, Option<String>) {
    match account.display_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => (name.to_owned(), Some(account.email.clone())),
        _ => (account.email.clone(), None),
    }
}

/// What opens the menu: the account whose mail is showing.
fn current_account(cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let store = store.read(cx);
    let card = h_flex().h(px(40.)).gap_2p5().px_1p5().rounded(px(8.));
    let account = match (store.accounts_state(), store.selected_account()) {
        // Not yet known: the card would flash and change.
        (Loadable::Loading, _) => return card.into_any_element(),
        (_, account) => account,
    };
    let (picture, lines) = match account {
        Some(account) => (avatar(account, px(28.)), account_lines(account)),
        None => (
            icon(IconName::UserCircle, px(28.), theme.text).into_any_element(),
            ("Not signed in".to_owned(), None),
        ),
    };
    card.debug_selector(|| "accounts".to_owned())
        .hover(move |style| style.bg(theme.surface))
        .child(picture)
        .child(name_and_email(lines, &theme))
        .child(icon(IconName::CaretUpDown, px(14.), theme.text_muted))
        .into_any_element()
}

fn name_and_email((title, subtitle): (String, Option<String>), theme: &Theme) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_sm()
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .children(subtitle.map(|email| {
            div()
                .truncate()
                .text_xs()
                .line_height(px(15.))
                .text_color(theme.text_muted)
                .child(SharedString::from(email))
        }))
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
    let new_account = (accounts.is_empty() || adding_another)
        .then(|| sign_in("sign-in", None, cx).p_1p5().items_start());
    // The card already shows the account whose mail is open, so only the others are listed.
    let current = store.selected_account().map(|a| a.id);
    let entries: Vec<_> = accounts
        .iter()
        .filter_map(|account| match Some(account.id) == current {
            true => sign_in_again(account, cx),
            false => Some(account_entry(account, cx)),
        })
        .collect();
    let manage = (!accounts.is_empty()).then(|| manage_accounts(cx));
    v_flex()
        // Wide enough for an address, and a longer one is cut short.
        .max_w(MAX_WIDTH)
        .p_1p5()
        .gap_0p5()
        .children(entries)
        .children(new_account)
        .children(manage)
        .into_any_element()
}

/// The way to the Accounts page of Settings.
fn manage_accounts(cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    h_flex()
        .id("manage-accounts")
        .debug_selector(|| "manage-accounts".to_owned())
        .gap_2p5()
        .px_1p5()
        .py_1()
        .rounded(px(8.))
        .text_size(px(13.))
        .text_color(theme.text_muted)
        .hover(move |style| style.bg(theme.surface))
        // As wide as a picture, so the text lines up with the names.
        .child(h_flex().flex_none().w(px(28.)).justify_center().child(icon(
            IconName::GearSix,
            px(16.),
            theme.text_muted,
        )))
        .child("Manage accounts")
        .on_click(cx.listener(|menu, _, window, cx| {
            menu.close(window, cx);
            window.dispatch_action(Box::new(ManageAccounts), cx);
        }))
        .into_any_element()
}

/// Another account: a click on it shows its mail.
fn account_entry(account: &Account, cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let id = account.id;
    let selector = format!("account-{}", id.get());
    let who = h_flex()
        .id(SharedString::from(selector.clone()))
        .debug_selector(|| selector)
        .gap_2p5()
        .p_1p5()
        .rounded(px(8.))
        .hover(move |style| style.bg(theme.surface))
        .child(avatar(account, px(28.)))
        .child(name_and_email(account_lines(account), &theme))
        .on_click(cx.listener(move |menu, _, window, cx| {
            menu.close(window, cx);
            AppStore::global(cx).update(cx, |store, cx| store.select_account(id, cx));
        }));
    v_flex()
        .gap_1()
        .child(who)
        .children(sign_in_again(account, cx))
        .into_any_element()
}

/// For an account Google signed out: what happened, and the way back in.
fn sign_in_again(account: &Account, cx: &mut Context<Dropdown>) -> Option<AnyElement> {
    if account.status != AccountStatus::NeedsReauth {
        return None;
    }
    let theme = *Theme::get(cx);
    let selector = format!("sign-in-again-{}", account.id.get());
    let notice = v_flex()
        .p_1p5()
        .gap_2()
        .child(
            div()
                .text_xs()
                .text_color(theme.attention)
                .child("Google signed this account out."),
        )
        .child(sign_in(&selector, Some(&account.email), cx).items_start());
    Some(notice.into_any_element())
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::test_support::{account, click, core_with_mail, start};
    use crate::views::{RootView, SettingsView};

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

    #[gpui::test]
    async fn the_menu_switches_between_several_accounts(cx: &mut TestAppContext) {
        let emails = ["ada@example.com", "bob@example.com"];
        let (core, _provider) = core_with_mail(&emails, vec![]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        assert!(!shows(cx, "account-2"), "only in the menu");
        click(cx, "accounts");
        assert!(!shows(cx, "account-1"), "the card shows it already");
        click(cx, "account-2");
        store.read_with(cx, |store, _| {
            assert_eq!(store.selected_account().unwrap().email, emails[1]);
        });
        assert!(!shows(cx, "accounts-menu"), "the menu closed");
        click(cx, "accounts");
        assert!(shows(cx, "account-1") && !shows(cx, "account-2"));
    }

    #[gpui::test]
    async fn manage_accounts_opens_settings_on_its_accounts_page(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        let store = start(cx, core);
        // Already open, on its first page.
        cx.update(SettingsView::open);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        click(cx, "accounts");
        click(cx, "manage-accounts");
        assert!(!shows(cx, "accounts-menu"), "the menu closed");
        let settings: Vec<_> = cx.update(|_, cx| {
            let windows = cx.windows().into_iter();
            windows
                .filter(|window| window.downcast::<SettingsView>().is_some())
                .collect()
        });
        assert_eq!(settings.len(), 1);
        let cx = &mut VisualTestContext::from_window(settings[0], cx);
        assert!(shows(cx, "settings-sign-out-1"));
    }

    #[gpui::test]
    async fn the_menu_is_as_wide_as_the_card_or_as_a_longer_address(cx: &mut TestAppContext) {
        let emails = ["ada@example.com", "ada.lovelace.at.work@example.com"];
        let (core, _provider) = core_with_mail(&emails, vec![]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        let widths = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            let card = cx.debug_bounds("accounts").unwrap();
            let menu = cx.debug_bounds("accounts-menu").unwrap();
            assert_eq!(menu.left(), card.left());
            (menu.size.width, card.size.width)
        };
        click(cx, "accounts");
        let (menu, card) = widths(cx);
        assert!(
            card < menu && menu <= MAX_WIDTH,
            "{menu} for a long address"
        );
        click(cx, "account-2");
        click(cx, "accounts");
        let (menu, card) = widths(cx);
        assert_eq!(menu, card, "for a short address");
    }

    #[gpui::test]
    async fn one_account_has_only_the_way_to_settings(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        click(cx, "accounts");
        assert!(!shows(cx, "account-1"));
        assert!(shows(cx, "manage-accounts"));
    }
}
