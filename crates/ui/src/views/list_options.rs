//! The three-dot menu in the app bar: how the mail list looks, and the way to Settings. On a
//! label of the user's own, it also changes that label's color, renames it or deletes it.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, PromptLevel, Rgba,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use paperplane_core::{Label, LabelColor};

use crate::actions::{OpenSettings, RenameLabel};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, Dropdown, IconName, icon};
use crate::views::layout::h_flex;

const ICON: Pixels = px(16.);

pub(crate) fn list_options(window: &mut Window, cx: &mut Context<Dropdown>) -> Dropdown {
    Dropdown::new(
        "list-options",
        |_| {
            Button::new("list-options")
                .icon(IconName::DotsThree)
                .variant(ButtonVariant::Ghost)
                .into_any_element()
        },
        px(200.),
        options,
        window,
        cx,
    )
}

fn options(cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let shows_previews = AppStore::global(cx).read(cx).shows_previews();
    // Each entry keeps a slot before its name, for a tick or an icon. Sized like the sidebar's.
    // The pointed-at one lights up, unless it has a color of its own.
    let entry = move |id: &'static str, mark: Option<IconName>, name: &'static str, color| {
        let lit = if color == theme.text_muted {
            theme.text
        } else {
            color
        };
        let mark = mark.map(|mark| {
            icon(mark, ICON, color).group_hover(id, move |style| style.text_color(lit))
        });
        h_flex()
            .id(id)
            .group(id)
            .debug_selector(|| id.to_owned())
            .gap_2()
            .px_2p5()
            .py_1()
            .rounded(px(6.))
            .text_size(px(13.))
            .hover(move |style| style.bg(theme.surface).text_color(lit))
            .child(div().flex_none().size(ICON).children(mark))
            .text_color(color)
            .child(div().flex_1().child(name))
    };
    let check = shows_previews.then_some(IconName::Check);
    let previews = entry(
        "toggle-previews",
        check,
        "Show preview text",
        theme.text_muted,
    )
    .on_click(cx.listener(move |menu, _, window, cx| {
        AppStore::global(cx).update(cx, |store, cx| {
            store.set_shows_previews(!shows_previews, cx);
        });
        menu.close(window, cx);
    }));
    let settings = entry(
        "open-settings",
        Some(IconName::GearSix),
        "Settings",
        theme.text_muted,
    )
    .child(div().text_xs().text_color(theme.text_muted).child("⌘,"))
    .on_click(cx.listener(|menu, _, window, cx| {
        menu.close(window, cx);
        window.dispatch_action(Box::new(OpenSettings), cx);
    }));
    let store = AppStore::global(cx).read(cx);
    let own = store
        .selected_label()
        .filter(|l| l.system().is_none())
        .cloned();
    let label_options = own.map(|label| {
        let rename = entry(
            "rename-label",
            Some(IconName::NotePencil),
            "Rename label",
            theme.text_muted,
        )
        .on_click(cx.listener(|menu, _, window, cx| {
            menu.close(window, cx);
            window.dispatch_action(Box::new(RenameLabel), cx);
        }));
        let trash = Some(IconName::Trash);
        let delete = entry("delete-label", trash, "Delete label", theme.danger).on_click(
            cx.listener(move |menu, _, window, cx| {
                menu.close(window, cx);
                ask_to_delete(&label, window, cx);
            }),
        );
        div()
            .child(div().my_1().h(px(1.)).bg(theme.divider))
            .child(colors(own_color(cx), cx))
            .child(rename)
            .child(delete)
    });
    div()
        .p_1()
        .child(previews)
        .child(settings)
        .children(label_options)
        .into_any_element()
}

fn own_color(cx: &Context<Dropdown>) -> Option<String> {
    let store = AppStore::global(cx).read(cx);
    store.selected_label().and_then(|l| l.color.clone())
}

// A dot in each of Gmail's colors, the label's own ticked.
fn colors(current: Option<String>, cx: &mut Context<Dropdown>) -> impl IntoElement {
    let swatches = LabelColor::PALETTE
        .into_iter()
        .enumerate()
        .map(|(i, color)| {
            let picked = current
                .as_deref()
                .is_some_and(|c| c.eq_ignore_ascii_case(color.background));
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
                        if let Some(label) = store.selected_label().map(|l| l.id) {
                            store.recolor_label(label, color, cx);
                        }
                    });
                    menu.close(window, cx);
                }))
        });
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
    use std::time::{Duration, Instant};

    use futures::executor::block_on;
    use gpui::{TestAppContext, VisualTestContext};
    use paperplane_core::LabelColor;
    use paperplane_core::test_support::{FakeMailProvider, MailCall};

    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, start, wait_for_threads,
    };
    use crate::views::{RootView, SettingsView};

    #[gpui::test]
    async fn previews_can_be_hidden_and_the_choice_is_saved(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core.clone());
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();
        let with_preview = cx.debug_bounds("thread-1").unwrap().size.height;
        assert!(cx.debug_bounds("preview-1").is_some());

        for shown in [false, true] {
            click(cx, "list-options");
            click(cx, "toggle-previews");
            finish_animations(cx);
            assert!(cx.debug_bounds("list-options-menu").is_none());
            assert_eq!(cx.debug_bounds("preview-1").is_some(), shown);
            let height = cx.debug_bounds("thread-1").unwrap().size.height;
            assert_eq!(height == with_preview, shown);

            let deadline = Instant::now() + Duration::from_secs(5);
            while block_on(core.preferences().shows_previews()) != Ok(shown) {
                assert!(Instant::now() < deadline, "the choice was never saved");
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[gpui::test]
    async fn the_menu_opens_settings(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 0).await;
        let settings = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            let windows = cx.update(|_, cx| cx.windows());
            windows
                .iter()
                .filter(|window| window.downcast::<SettingsView>().is_some())
                .count()
        };
        assert_eq!(settings(cx), 0);
        click(cx, "list-options");
        click(cx, "open-settings");
        assert_eq!(settings(cx), 1);
        assert!(cx.debug_bounds("list-options-menu").is_none());
    }

    // Until the provider is asked for one, returning it.
    fn wait_for_call(
        cx: &mut VisualTestContext,
        provider: &FakeMailProvider,
        wanted: impl Fn(&MailCall) -> bool,
    ) -> MailCall {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(Instant::now() < deadline, "the provider was never asked");
            cx.run_until_parked();
            if let Some(call) = provider.take_calls().into_iter().find(&wanted) {
                return call;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    async fn a_label_of_the_users_own_is_recolored_renamed_and_deleted_from_the_menu(
        cx: &mut TestAppContext,
    ) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        click(cx, "list-options");
        assert!(
            cx.debug_bounds("rename-label").is_none(),
            "not on the Inbox"
        );
        cx.simulate_keystrokes("escape");

        click(cx, "label-Label_7");
        cx.run_until_parked();
        click(cx, "list-options");
        click(cx, "label-recolor-0");
        let red = Some(LabelColor::PALETTE[0]);
        let color = |cx: &mut VisualTestContext| {
            store.read_with(cx, |store, _| store.selected_label().unwrap().color.clone())
        };
        assert_eq!(color(cx).as_deref(), Some("#fb4c2f"), "shown at once");
        let call = wait_for_call(cx, &provider, |c| matches!(c, MailCall::UpdateLabel(..)));
        let receipts = ("Label_7".to_owned(), "Receipts".to_owned());
        assert_eq!(
            call,
            MailCall::UpdateLabel(receipts.0.clone(), receipts.1, red)
        );

        click(cx, "list-options");
        click(cx, "rename-label");
        cx.run_until_parked();
        assert!(cx.debug_bounds("new-label").is_some());
        assert!(
            cx.debug_bounds("label-Label_7").is_none(),
            "the form takes its place"
        );
        assert!(cx.debug_bounds("new-label-color").is_some());
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("Bills");
        cx.simulate_keystrokes("enter");
        let call = wait_for_call(cx, &provider, |c| matches!(c, MailCall::UpdateLabel(..)));
        assert_eq!(
            call,
            MailCall::UpdateLabel(receipts.0.clone(), "Bills".to_owned(), red)
        );
        cx.condition(&store, |store, _| {
            store.selected_label().is_some_and(|l| l.name == "Bills")
        })
        .await;
        assert!(cx.debug_bounds("new-label").is_none());
        assert!(cx.debug_bounds("label-Label_7").is_some());

        click(cx, "list-options");
        click(cx, "delete-label");
        cx.run_until_parked();
        cx.simulate_prompt_answer("Delete");
        let call = wait_for_call(cx, &provider, |c| matches!(c, MailCall::DeleteLabel(..)));
        assert_eq!(call, MailCall::DeleteLabel(receipts.0));
        cx.condition(&store, |store, _| {
            store.labels().iter().all(|l| l.remote_id != "Label_7")
        })
        .await;
        let shown = store.read_with(cx, |store, _| {
            store.selected_label().and_then(|l| l.system())
        });
        assert_eq!(shown, Some(paperplane_core::SystemLabel::Inbox));
    }

    #[gpui::test]
    async fn a_saved_choice_applies_at_start(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        block_on(core.preferences().set_shows_previews(false)).unwrap();
        let store = start(cx, core);
        store.read_with(cx, |store, _| assert!(!store.shows_previews()));
    }
}
