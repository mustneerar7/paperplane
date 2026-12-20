use gpui::{
    App, Entity, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};

use crate::actions::Compose;
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, ButtonVariant, Dropdown, IconName, nav_item};
use crate::views::layout::{h_flex, v_flex};
use crate::views::navigation::label_look;
use crate::window::{TITLE_BAR_HEIGHT, moves_window};

fn compose_button() -> Button {
    Button::new("compose")
        .label("Compose")
        .icon(IconName::NotePencil)
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Large)
        .pill()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(Compose), cx))
}

pub(crate) fn sidebar(account_menu: Entity<Dropdown>, cx: &App) -> impl IntoElement + use<> {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let store = store.read(cx);
    let selected = store.selected_label().map(|l| l.id);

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
            .on_click(move |_, _, cx| {
                AppStore::global(cx).update(cx, |store, cx| store.select_label(id, cx));
            })
        })
        .collect();

    v_flex()
        .w(px(240.))
        .h_full()
        .flex_shrink_0()
        .px_3()
        .pb_3()
        .border_r_1()
        .border_color(theme.divider)
        .child(moves_window(div()).flex_none().h(TITLE_BAR_HEIGHT))
        .child(h_flex().flex_none().pb_4().child(compose_button()))
        .child(
            v_flex()
                .id("labels")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_0p5()
                .children(labels),
        )
        .child(h_flex().flex_none().pt_2().child(account_menu))
}
