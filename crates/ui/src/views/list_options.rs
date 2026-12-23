//! The three-dot menu in the app bar: how the mail list looks, and the way to Settings. On a
//! label of the user's own, it also changes that label's color, renames it or deletes it.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window,
    div, px,
};

use crate::actions::OpenSettings;
use crate::keys;
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{
    Button, ButtonVariant, Dropdown, IconName, menu_divider, menu_entry,
};
use crate::views::label_options::label_options;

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
    let entry = |id: &'static str, mark: Option<IconName>, name: &'static str, color| {
        menu_entry(id, mark, name, color, &theme)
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
    .children(
        keys::label(&OpenSettings, cx)
            .map(|keys| div().text_xs().text_color(theme.text_muted).child(keys)),
    )
    .on_click(cx.listener(|menu, _, window, cx| {
        menu.close(window, cx);
        window.dispatch_action(Box::new(OpenSettings), cx);
    }));
    let store = AppStore::global(cx).read(cx);
    let own = store
        .selected_label()
        .filter(|l| l.system().is_none())
        .cloned();
    let own = own.map(|label| {
        div()
            .child(menu_divider(&theme))
            .child(label_options(label, cx))
    });
    div()
        .p_1()
        .child(previews)
        .child(settings)
        .children(own)
        .into_any_element()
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
        cx.simulate_keystrokes("secondary-a");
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
