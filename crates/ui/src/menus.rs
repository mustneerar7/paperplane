//! The macOS menu bar.
//!
//! Each item dispatches an action that a button or a key already uses, and shows the key bound
//! to it in `actions.rs` or in the view. macOS greys out an item while nothing in the focused
//! window answers its action: Reply is live in a thread window only, and the Format menu while
//! the caret is in a message body.
//!
//! A tick cannot be changed on a menu that is already set, so the menus are set again when one
//! of the ticked items changes.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Menu, MenuItem, OsAction, SystemMenuType};

use paperplane_core::UpdateState;

use crate::actions::{
    AttachFiles, CheckForUpdates, CloseWindow, Compose, Copy, Cut, Hide, HideOthers, Minimize,
    OpenSettings, Paste, Quit, Redo, Refresh, Search, SelectAll, ShowAll, ShowDrafts,
    ShowImportant, ShowInbox, ShowSent, SignIn, TogglePreviews, ToggleTheme, Undo, Zoom,
};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::{
    BodyText, Bold, BulletList, ClearFormatting, Forward, Heading1, Heading2, Italic, Link,
    NumberedList, Quote, Reply, ReplyAll, SaveFile, SendMessage, ShowBcc, ShowCc, Strikethrough,
    Underline,
};

/// What the ticked items show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ticks {
    previews: bool,
    dark: bool,
}

impl Ticks {
    fn read(store: &AppStore, cx: &App) -> Self {
        Self {
            previews: store.shows_previews(),
            dark: Theme::get(cx).is_dark,
        }
    }
}

/// Call it after the keys are bound, since a menu item takes its shortcut when it is made.
/// Does nothing where GPUI shows no menu bar.
pub(crate) fn init(cx: &mut App) {
    if !cx.platform_info().is_mac() {
        return;
    }
    let store = AppStore::global(cx);
    let ticks = Ticks::read(store.read(cx), cx);
    let updates = *store.read(cx).update_state() != UpdateState::Off;
    cx.set_menus(menus(ticks, updates));

    let shown = Rc::new(Cell::new(ticks));
    let update = move |store: &AppStore, cx: &App| {
        let ticks = Ticks::read(store, cx);
        if shown.replace(ticks) != ticks {
            cx.set_menus(menus(ticks, updates));
        }
    };
    cx.observe(&store, {
        let update = update.clone();
        move |store, cx| update(store.read(cx), cx)
    })
    .detach();
    // Weak, so the store can still be freed at quit.
    let store = store.downgrade();
    cx.observe_global::<Theme>(move |cx| {
        if let Some(store) = store.upgrade() {
            update(store.read(cx), cx);
        }
    })
    .detach();
}

/// `updates` tells whether this build has an updater.
fn menus(ticks: Ticks, updates: bool) -> Vec<Menu> {
    let separator = MenuItem::separator;
    let check = updates.then(|| MenuItem::action("Check for Updates…", CheckForUpdates));
    vec![
        Menu::new("Paperplane").items(
            [MenuItem::action("Settings…", OpenSettings)]
                .into_iter()
                .chain(check)
                .chain([
                    MenuItem::action("Sign In with Google…", SignIn),
                    separator(),
                    MenuItem::os_submenu("Services", SystemMenuType::Services),
                    separator(),
                    MenuItem::action("Hide Paperplane", Hide),
                    MenuItem::action("Hide Others", HideOthers),
                    MenuItem::action("Show All", ShowAll),
                    separator(),
                    MenuItem::action("Quit Paperplane", Quit),
                ]),
        ),
        Menu::new("File").items([
            MenuItem::action("New Message", Compose),
            separator(),
            MenuItem::action("Attach Files…", AttachFiles),
            MenuItem::action("Save Attachment As…", SaveFile),
            separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        // The system's own panels, such as the one to pick files, answer the OS actions.
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Show Preview Text", TogglePreviews).checked(ticks.previews),
            MenuItem::action("Dark Appearance", ToggleTheme).checked(ticks.dark),
        ]),
        Menu::new("Mailbox").items([
            MenuItem::action("Check for New Mail", Refresh),
            MenuItem::action("Search…", Search),
            separator(),
            MenuItem::action("Inbox", ShowInbox),
            MenuItem::action("Sent", ShowSent),
            MenuItem::action("Important", ShowImportant),
            MenuItem::action("Drafts", ShowDrafts),
        ]),
        Menu::new("Message").items([
            MenuItem::action("Send", SendMessage),
            separator(),
            MenuItem::action("Reply", Reply),
            MenuItem::action("Reply All", ReplyAll),
            MenuItem::action("Forward", Forward),
            separator(),
            MenuItem::action("Add Cc", ShowCc),
            MenuItem::action("Add Bcc", ShowBcc),
        ]),
        Menu::new("Format").items([
            MenuItem::action("Bold", Bold),
            MenuItem::action("Italic", Italic),
            MenuItem::action("Underline", Underline),
            MenuItem::action("Strikethrough", Strikethrough),
            separator(),
            MenuItem::action("Heading 1", Heading1),
            MenuItem::action("Heading 2", Heading2),
            MenuItem::action("Body", BodyText),
            separator(),
            MenuItem::action("Bulleted List", BulletList),
            MenuItem::action("Numbered List", NumberedList),
            MenuItem::action("Quote", Quote),
            separator(),
            MenuItem::action("Add Link…", Link),
            MenuItem::action("Clear Formatting", ClearFormatting),
        ]),
        // macOS lists the open windows under a menu with this name.
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{
        Action, AnyWindowHandle, AppContext as _, OperatingSystem, OwnedMenuItem, TestAppContext,
    };
    use paperplane_core::UpdateSupport;
    use paperplane_core::test_support::{FakeUpdater, InMemorySettings};

    use super::*;
    use crate::test_support::{builder_with, memory_core, run_on, start};
    use crate::views::{ComposeView, RootView, SettingsView};

    struct Item {
        name: String,
        action: Box<dyn Action>,
        checked: bool,
    }

    fn start_with_menus(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Mac, cx);
        start(cx, memory_core());
        cx.update(init);
    }

    fn items(cx: &mut TestAppContext) -> Vec<Item> {
        let menus = cx.update(|cx| cx.get_menus()).unwrap();
        let items = menus.into_iter().flat_map(|menu| menu.items);
        items
            .filter_map(|item| match item {
                OwnedMenuItem::Action {
                    name,
                    action,
                    checked,
                    ..
                } => Some(Item {
                    name,
                    action,
                    checked,
                }),
                _ => None,
            })
            .collect()
    }

    /// Whether the window, when it is the one in front, has the item live.
    fn is_live(name: &str, window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.run_until_parked();
        let items = items(cx);
        let item = items.iter().find(|item| item.name == name).unwrap();
        cx.update_window(window, |_, window, cx| {
            window.is_action_available(item.action.as_ref(), cx)
        })
        .unwrap()
    }

    fn is_ticked(name: &str, cx: &mut TestAppContext) -> bool {
        cx.run_until_parked();
        let items = items(cx);
        items.iter().find(|item| item.name == name).unwrap().checked
    }

    #[gpui::test]
    async fn the_menu_bar_has_the_menus_a_mac_app_has(cx: &mut TestAppContext) {
        start_with_menus(cx);
        let menus = cx.update(|cx| cx.get_menus()).unwrap();
        let names: Vec<_> = menus.iter().map(|menu| menu.name.to_string()).collect();
        assert_eq!(
            names,
            [
                "Paperplane",
                "File",
                "Edit",
                "View",
                "Mailbox",
                "Message",
                "Format",
                "Window"
            ]
        );
    }

    #[gpui::test]
    async fn windows_gets_no_menu_bar(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Windows, cx);
        start(cx, memory_core());
        cx.update(init);
        assert!(cx.update(|cx| cx.get_menus()).is_none_or(|m| m.is_empty()));
    }

    #[gpui::test]
    async fn only_a_build_with_an_updater_can_check_for_updates(cx: &mut TestAppContext) {
        let has_item = |cx: &mut TestAppContext| {
            let items = items(cx);
            items.iter().any(|item| item.name == "Check for Updates…")
        };
        start_with_menus(cx);
        assert!(!has_item(cx));
        let updater = Arc::new(FakeUpdater::new(UpdateSupport::AnnouncesOnly));
        let settings = Arc::new(InMemorySettings::new());
        let core = builder_with(settings).updater(updater).build().unwrap();
        start(cx, core);
        cx.update(init);
        assert!(has_item(cx));
    }

    #[gpui::test]
    async fn every_item_shows_a_shortcut_but_these(cx: &mut TestAppContext) {
        start_with_menus(cx);
        let items = items(cx);
        let keymap = cx.update(|cx| cx.key_bindings());
        let keymap = keymap.borrow();
        let without: Vec<_> = items
            .iter()
            .filter(|item| keymap.bindings_for_action(item.action.as_ref()).count() == 0)
            .map(|item| item.name.as_str())
            .collect();
        assert_eq!(
            without,
            [
                "Sign In with Google…",
                "Show All",
                "Show Preview Text",
                "Zoom"
            ]
        );
    }

    #[gpui::test]
    async fn an_item_is_live_only_where_its_action_is_answered(cx: &mut TestAppContext) {
        start_with_menus(cx);
        let main = cx.add_window(RootView::new);
        for name in [
            "New Message",
            "Check for New Mail",
            "Search…",
            "Inbox",
            "Close Window",
        ] {
            assert!(is_live(name, main.into(), cx), "{name} in the main window");
        }
        for name in ["Send", "Reply", "Bold", "Copy", "Attach Files…"] {
            assert!(!is_live(name, main.into(), cx), "{name} in the main window");
        }

        cx.update(ComposeView::open);
        cx.run_until_parked();
        let compose = cx.update(|cx| cx.windows().into_iter().next_back().unwrap());
        let compose = compose.downcast::<ComposeView>().unwrap();
        // The caret starts in To, which is plain text.
        for name in ["Send", "Add Cc", "Attach Files…", "Copy", "Paste", "Undo"] {
            assert!(is_live(name, compose.into(), cx), "{name} while writing");
        }
        for name in ["Reply", "Inbox", "Search…", "Bold"] {
            assert!(!is_live(name, compose.into(), cx), "{name} while writing");
        }
        // To, then the subject, then the body.
        cx.simulate_keystrokes(compose.into(), "tab tab");
        for name in ["Bold", "Heading 1", "Add Link…", "Copy", "Send"] {
            assert!(is_live(name, compose.into(), cx), "{name} in the body");
        }
    }

    #[gpui::test]
    async fn a_ticked_item_follows_what_it_shows(cx: &mut TestAppContext) {
        start_with_menus(cx);
        let before = (
            is_ticked("Show Preview Text", cx),
            is_ticked("Dark Appearance", cx),
        );
        cx.update(|cx| cx.dispatch_action(&TogglePreviews));
        assert_eq!(is_ticked("Show Preview Text", cx), !before.0);
        assert_eq!(is_ticked("Dark Appearance", cx), before.1);
        cx.update(|cx| cx.dispatch_action(&ToggleTheme));
        assert_eq!(is_ticked("Dark Appearance", cx), !before.1);
    }

    #[gpui::test]
    async fn close_window_closes_a_window_that_has_nothing_to_save(cx: &mut TestAppContext) {
        start_with_menus(cx);
        cx.update(SettingsView::open);
        cx.run_until_parked();
        let settings = cx.update(|cx| cx.windows().into_iter().next_back().unwrap());
        cx.update_window(settings, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(settings, "secondary-w");
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()));
    }
}
