//! What can be done to a label of the user's own: another color, another name, or deleting it.
//! The three-dot menu in the app bar has these for the label that is open, and the menu on a
//! label in the sidebar for that one.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, Pixels, PromptLevel,
    Rgba, StatefulInteractiveElement, Styled, Window, div, px,
};
use paperplane_core::{Label, LabelColor, LabelId};

use crate::actions::RenameLabel;
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Dropdown, IconName, icon, marked_entry};
use crate::views::layout::h_flex;

const BUTTON: Pixels = px(20.);

/// The three dots on a label in the sidebar, with their menu.
pub(crate) fn label_menu_button(
    label: &Label,
    window: &mut Window,
    cx: &mut Context<Dropdown>,
) -> Dropdown {
    let id = label.id;
    let selector = format!("label-options-{}", label.remote_id);
    Dropdown::new(
        selector.clone(),
        move |cx| {
            let theme = *Theme::get(cx);
            let selector = selector.clone();
            h_flex()
                .debug_selector(|| selector)
                .size(BUTTON)
                .justify_center()
                .rounded(px(4.))
                .hover(move |style| style.bg(theme.surface_active))
                .child(icon(IconName::DotsThree, px(16.), theme.text_muted))
                .into_any_element()
        },
        px(200.),
        move |cx| {
            let labels = AppStore::global(cx).read(cx).labels();
            let label = labels.iter().find(|l| l.id == id).cloned();
            div()
                .p_1()
                .children(label.map(|label| label_options(label, cx)))
                .into_any_element()
        },
        window,
        cx,
    )
    .in_row(BUTTON)
}

/// The entries for `label`, to go in a menu.
pub(crate) fn label_options(label: Label, cx: &mut Context<Dropdown>) -> Div {
    let theme = *Theme::get(cx);
    let id = label.id;
    let rename = marked_entry(
        "rename-label",
        Some(IconName::NotePencil),
        "Rename label",
        theme.text_muted,
        &theme,
    )
    .on_click(cx.listener(move |menu, _, window, cx| {
        menu.close(window, cx);
        window.dispatch_action(Box::new(RenameLabel(id)), cx);
    }));
    let colors = colors(id, label.color.as_deref(), cx);
    let delete = marked_entry(
        "delete-label",
        Some(IconName::Trash),
        "Delete label",
        theme.danger,
        &theme,
    )
    .on_click(cx.listener(move |menu, _, window, cx| {
        menu.close(window, cx);
        ask_to_delete(&label, window, cx);
    }));
    div().child(colors).child(rename).child(delete)
}

// A dot in each of Gmail's colors, the label's own ticked.
fn colors(
    label: LabelId,
    current: Option<&str>,
    cx: &mut Context<Dropdown>,
) -> impl IntoElement + use<> {
    let swatches: Vec<AnyElement> = LabelColor::PALETTE
        .into_iter()
        .enumerate()
        .map(|(i, color)| {
            let picked = current.is_some_and(|c| c.eq_ignore_ascii_case(color.background));
            let rgba = |hex: &str| Rgba::try_from(hex).unwrap_or_default();
            div()
                .id(("label-recolor", i))
                .debug_selector(move || format!("label-recolor-{i}"))
                .flex_none()
                .size(px(14.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(color.background))
                .cursor_pointer()
                .when(picked, |this| {
                    this.child(icon(IconName::Check, px(10.), rgba(color.text).into()))
                })
                .on_click(cx.listener(move |menu, _, window, cx| {
                    AppStore::global(cx).update(cx, |store, cx| {
                        store.recolor_label(label, color, cx);
                    });
                    menu.close(window, cx);
                }))
                .into_any_element()
        })
        .collect();
    h_flex()
        .debug_selector(|| "label-colors-row".to_owned())
        .gap_1p5()
        .px_2p5()
        .py_1p5()
        .children(swatches)
}

fn ask_to_delete(label: &Label, window: &mut Window, cx: &mut Context<Dropdown>) {
    let question = format!("Delete the label “{}”?", label.name);
    let answer = window.prompt(
        PromptLevel::Warning,
        &question,
        Some("Its mail stays where it is. The label is deleted in Gmail too."),
        &["Delete", "Cancel"],
        cx,
    );
    let id = label.id;
    cx.spawn(async move |_, cx| {
        if answer.await == Ok(0) {
            cx.update(|cx| {
                AppStore::global(cx).update(cx, |store, cx| store.delete_label(id, cx));
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
    use paperplane_core::SystemLabel;
    use paperplane_core::test_support::FakeMailProvider;

    use super::*;
    use crate::test_support::{click, core_with_mail, inbox_message, start, wait_for_threads};
    use crate::views::RootView;

    const ROW: &str = "label-Label_7";
    const DOTS: &str = "label-options-Label_7";
    const MENU: &str = "label-options-Label_7-menu";

    async fn inbox(
        cx: &mut TestAppContext,
    ) -> (
        Entity<AppStore>,
        Arc<FakeMailProvider>,
        &mut VisualTestContext,
    ) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();
        (store, provider, cx)
    }

    fn point_at(cx: &mut VisualTestContext, selector: &'static str) {
        let target = cx.debug_bounds(selector).expect(selector);
        cx.simulate_mouse_move(target.center(), None, Modifiers::none());
        cx.run_until_parked();
    }

    fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        cx.run_until_parked();
        cx.debug_bounds(selector).is_some()
    }

    fn is_on_inbox(cx: &mut VisualTestContext, store: &Entity<AppStore>) -> bool {
        let open = store.read_with(cx, |store, _| {
            store.selected_label().and_then(Label::system)
        });
        open == Some(SystemLabel::Inbox)
    }

    #[gpui::test]
    async fn pointing_at_a_label_shows_its_menu_button(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        assert!(!shows(cx, DOTS));
        point_at(cx, "label-INBOX");
        assert!(!shows(cx, "label-options-INBOX"), "not one of the user's");
        point_at(cx, ROW);
        assert!(shows(cx, DOTS));
        point_at(cx, DOTS);
        assert!(shows(cx, DOTS), "it stays under the pointer");

        click(cx, DOTS);
        assert!(shows(cx, MENU));
        point_at(cx, "threads");
        assert!(shows(cx, DOTS) && shows(cx, MENU), "open until dismissed");
        click(cx, DOTS);
        assert!(!shows(cx, MENU));
        assert!(is_on_inbox(cx, &store), "the label itself was not opened");
    }

    #[gpui::test]
    async fn the_menu_changes_its_label_and_not_the_open_one(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        let color = |cx: &mut VisualTestContext| {
            store.read_with(cx, |store, _| {
                let label = store.labels().iter().find(|l| l.remote_id == "Label_7");
                label.unwrap().color.clone()
            })
        };
        point_at(cx, ROW);
        click(cx, DOTS);
        click(cx, "label-recolor-0");
        assert_eq!(
            color(cx).as_deref(),
            Some(LabelColor::PALETTE[0].background)
        );
        assert!(!shows(cx, MENU));
        assert!(is_on_inbox(cx, &store));

        point_at(cx, ROW);
        click(cx, DOTS);
        click(cx, "rename-label");
        assert!(
            shows(cx, "new-label") && !shows(cx, ROW),
            "the form is in its place"
        );
        cx.simulate_keystrokes("escape");
        assert!(shows(cx, ROW));

        point_at(cx, ROW);
        click(cx, DOTS);
        click(cx, "delete-label");
        cx.simulate_prompt_answer("Delete");
        cx.condition(&store, |store, _| {
            store.labels().iter().all(|l| l.remote_id != "Label_7")
        })
        .await;
        assert!(is_on_inbox(cx, &store));
    }
}
