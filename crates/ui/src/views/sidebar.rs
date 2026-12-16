use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use paperplane_core::Account;

use crate::actions::{Compose, ShowAccounts, ToggleTheme};
use crate::store::{AppStore, Loadable};
use crate::theme::Theme;
use crate::views::RootView;
use crate::views::components::{Button, ButtonSize, ButtonVariant, IconName, avatar, nav_item};
use crate::views::layout::{h_flex, v_flex};
use crate::views::navigation::{Page, label_look};
use crate::window::{TITLE_BAR_HEIGHT, moves_window};

fn theme_toggle(theme: &Theme) -> Button {
    let icon = if theme.is_dark {
        IconName::Sun
    } else {
        IconName::Moon
    };
    Button::new("toggle-theme")
        .icon(icon)
        .variant(ButtonVariant::Ghost)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx))
}

fn compose_button() -> Button {
    Button::new("compose")
        .label("Compose")
        .icon(IconName::NotePencil)
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Large)
        .pill()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(Compose), cx))
}

pub(crate) fn sidebar(current: Page, cx: &mut Context<RootView>) -> impl IntoElement + use<> {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let store = store.read(cx);
    let on_mail = current == Page::Mail;
    let selected = store.selected_label().filter(|_| on_mail).map(|l| l.id);

    let labels: Vec<_> = store
        .labels()
        .iter()
        .map(|label| {
            let (id, look) = (label.id, label_look(label));
            nav_item(
                format!("label-{}", label.remote_id),
                look.icon,
                look.name,
                label.unread_count,
                Some(id) == selected,
                &theme,
            )
            .on_click(cx.listener(move |root, _, window, cx| {
                AppStore::global(cx).update(cx, |store, cx| store.select_label(id, cx));
                root.show(Page::Mail, window, cx);
            }))
        })
        .collect();

    let accounts = match store.accounts_state() {
        Loadable::Ready(accounts) if accounts.len() > 1 => accounts.as_slice(),
        _ => &[],
    };
    let current_account = store.selected_account().map(|a| a.id);
    let switcher = (!accounts.is_empty()).then(|| {
        let rows = accounts.iter().map(|account| {
            let id = account.id;
            account_row(account, Some(id) == current_account, &theme).on_click(cx.listener(
                move |root, _, window, cx| {
                    AppStore::global(cx).update(cx, |store, cx| store.select_account(id, cx));
                    root.show(Page::Mail, window, cx);
                },
            ))
        });
        v_flex().flex_none().gap_0p5().pb_4().children(rows)
    });

    let accounts_item = nav_item(
        "nav-accounts",
        IconName::UserCircle,
        "Accounts",
        0,
        current == Page::Accounts,
        &theme,
    )
    .flex_1()
    .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowAccounts), cx));

    v_flex()
        .w(px(220.))
        .h_full()
        .flex_shrink_0()
        .px_3()
        .pb_3()
        .border_r_1()
        .border_color(theme.divider)
        .child(moves_window(div()).flex_none().h(TITLE_BAR_HEIGHT))
        .child(h_flex().flex_none().pb_4().child(compose_button()))
        .children(switcher)
        .child(
            v_flex()
                .id("labels")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_0p5()
                .children(labels),
        )
        .child(
            h_flex()
                .flex_none()
                .pt_2()
                .gap_1()
                .child(accounts_item)
                .child(theme_toggle(&theme)),
        )
}

fn account_row(account: &Account, selected: bool, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    let selector = format!("account-{}", account.id.get());
    let (color, weight) = if selected {
        (theme.text, FontWeight::MEDIUM)
    } else {
        (theme.text_muted, FontWeight::NORMAL)
    };
    let hover = theme.surface;
    h_flex()
        .id(selector.clone())
        .debug_selector(|| selector)
        .gap_2p5()
        .px_2p5()
        .py_1()
        .rounded(px(6.))
        .text_xs()
        .text_color(color)
        .font_weight(weight)
        .hover(move |style| style.bg(hover))
        .child(avatar(account, px(18.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(account.email.clone()),
        )
}
