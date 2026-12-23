use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Transformation, Window, div, percentage, px,
};
use paperplane_core::{Label, LabelId, UpdateState};

use crate::actions::{Compose, NewLabel};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, Dropdown, ITEM_WITH_BUTTON, IconName, icon, nav_item,
};
use crate::views::label_options::label_menu_button;
use crate::views::layout::{h_flex, v_flex};
use crate::views::navigation::label_look;
use crate::views::new_label::NewLabelForm;
use crate::views::settings::SettingsView;
use crate::views::settings::about::restart_button;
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

/// Only for an update that waits for the user.
fn update_button(store: &AppStore, cx: &App) -> Option<Button> {
    match store.update_state() {
        UpdateState::Ready(_) => Some(restart_button(cx).variant(ButtonVariant::Secondary)),
        UpdateState::Available(_) => Some(
            Button::new("update-available")
                .label("Update available")
                .on_click(|_, _, cx| SettingsView::open_about(cx)),
        ),
        _ => None,
    }
}

pub(crate) fn sidebar(
    account_menu: Entity<Dropdown>,
    label_form: Option<(Option<LabelId>, Entity<NewLabelForm>)>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let own = store.read(cx).labels().iter();
    let own: Vec<Label> = own.filter(|l| l.system().is_none()).cloned().collect();
    let menus: HashMap<LabelId, Entity<Dropdown>> = own
        .iter()
        .map(|label| {
            let key = format!("label-options-{}", label.id.get());
            let menu =
                window.use_keyed_state(key, cx, |window, cx| label_menu_button(label, window, cx));
            (label.id, menu)
        })
        .collect();
    let store = store.read(cx);
    let selected = store.selected_label().map(|l| l.id);
    let expanded = store.labels_expanded();

    let item = |label: &Label, unread: i64| {
        let (id, look) = (label.id, label_look(label));
        nav_item(
            format!("label-{}", label.remote_id),
            look.icon,
            look.name,
            unread,
            Some(id) == selected,
            &theme,
        )
        .on_click(move |_, _, cx| {
            AppStore::global(cx).update(cx, |store, cx| store.select_label(id, cx));
        })
    };
    let own_item = |label: &Label| {
        let menu = menus.get(&label.id);
        let open = menu.is_some_and(|menu| menu.read(cx).is_open());
        let unread = if open { 0 } else { label.unread_count };
        div()
            .relative()
            .group(ITEM_WITH_BUTTON)
            .child(item(label, unread).when(open, |this| this.bg(theme.surface)))
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .right(px(6.))
                    .h_full()
                    // Over the end of a long name.
                    .bg(theme.surface)
                    .when(!open, |this| {
                        this.invisible()
                            .group_hover(ITEM_WITH_BUTTON, |style| style.visible())
                    })
                    .children(menu.cloned()),
            )
            .into_any_element()
    };
    let system = store.labels().iter().filter(|l| l.system().is_some());
    // Shown once the labels are in, so there is somewhere to make the first one.
    let has_heading = !store.labels().is_empty();
    let system: Vec<_> = system
        .map(|label| item(label, label.unread_count))
        .collect();
    let (editing, form) = match label_form {
        Some((editing, form)) => (editing, Some(form)),
        None => (None, None),
    };
    let form_at = |at: Option<LabelId>| {
        let form = form.clone().filter(|_| editing == at);
        form.map(|form| div().px_2p5().py_2().child(form).into_any_element())
    };
    let new_label = form_at(None);
    let user: Vec<_> = own
        .iter()
        .filter(|_| expanded)
        .map(|label| form_at(Some(label.id)).unwrap_or_else(|| own_item(label)))
        .collect();

    v_flex()
        .w(px(240.))
        .h_full()
        .flex_shrink_0()
        .px_3()
        .pb_3()
        .border_r_1()
        .border_color(theme.divider)
        .child(moves_window(div(), cx).flex_none().h(TITLE_BAR_HEIGHT))
        .child(h_flex().flex_none().pb_4().child(compose_button()))
        .child(
            v_flex()
                .id("labels")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_0p5()
                .children(system)
                .when(has_heading, |this| {
                    this.child(labels_heading(expanded, &theme))
                })
                .children(new_label)
                .children(user),
        )
        .children(update_button(store, cx).map(|button| h_flex().flex_none().pt_2().child(button)))
        .child(h_flex().flex_none().pt_2().child(account_menu))
}

fn labels_heading(expanded: bool, theme: &Theme) -> impl IntoElement {
    let caret = icon(IconName::CaretDown, px(11.), theme.text_muted);
    let caret = if expanded {
        caret
    } else {
        caret.with_transformation(Transformation::rotate(percentage(0.75)))
    };
    let hover = theme.surface;
    let pressed = theme.surface_hover;
    let new = div()
        .id("new-label-button")
        .debug_selector(|| "new-label-button".to_owned())
        .flex_none()
        .size(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .hover(move |style| style.bg(pressed))
        .child(icon(IconName::Plus, px(11.), theme.text_muted))
        .on_click(|_, window, cx| {
            // Or the heading would fold the labels away too.
            cx.stop_propagation();
            window.dispatch_action(Box::new(NewLabel), cx);
        });
    h_flex()
        .id("labels-heading")
        .debug_selector(|| "labels-heading".to_owned())
        .mt_4()
        .justify_between()
        .px_2p5()
        .py_1()
        .rounded(px(6.))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_muted)
        .hover(move |style| style.bg(hover))
        .child("Labels")
        .child(h_flex().gap_1().child(new).child(caret))
        .on_click(|_, _, cx| {
            AppStore::global(cx).update(cx, |store, cx| {
                store.set_labels_expanded(!store.labels_expanded(), cx);
            });
        })
}
