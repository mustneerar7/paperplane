//! Actions and their key bindings.
//!
//! An action names *what* the user wants ("refresh"), never *how* they asked (a key, a
//! click, a menu item). Keys are mapped to actions here and in the views, through `keys.rs`;
//! each view decides what an action means while it has focus. So adding a menu item or a
//! command palette later means dispatching the same action, not writing new behaviour.

use gpui::{Action, App, Window, actions};
use paperplane_core::LabelId;

use crate::keys::{self, mac, other, shared};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::updates;
use crate::views::{ComposeView, RecipientInput, RichEditor, SettingsView, TextInput, ThreadView};

actions!(
    paperplane,
    [
        SignIn,
        Quit,
        ShowInbox,
        ShowSent,
        ShowImportant,
        ShowDrafts,
        ToggleTheme,
        Compose,
        NewLabel,
        AttachFiles,
        OpenSettings,
        ManageAccounts,
        CheckForUpdates,
        RestartToUpdate,
        Refresh,
        Search,
        TogglePreviews,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        SelectAll,
        CloseWindow,
        Minimize,
        Zoom,
        Hide,
        HideOthers,
        ShowAll,
    ]
);

/// Opens the form that changes this label.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = paperplane, no_json)]
pub(crate) struct RenameLabel(pub(crate) LabelId);

pub(crate) fn init(cx: &mut App) {
    keys::bind(
        [
            // No context: fires whatever has focus.
            shared("secondary-q", Quit, None),
            shared("secondary-1", ShowInbox, None),
            shared("secondary-2", ShowSent, None),
            shared("secondary-3", ShowImportant, None),
            shared("secondary-4", ShowDrafts, None),
            shared("secondary-shift-l", ToggleTheme, None),
            shared("secondary-n", Compose, None),
            shared("secondary-r", Refresh, None),
            other("f5", Refresh, None),
            shared("secondary-f", Search, None),
            shared("secondary-,", OpenSettings, None),
            shared("secondary-w", CloseWindow, None),
            mac("cmd-m", Minimize, None),
            mac("cmd-h", Hide, None),
            mac("cmd-alt-h", HideOthers, None),
        ],
        cx,
    );

    TextInput::init(cx);
    RichEditor::init(cx);
    RecipientInput::init(cx);
    ComposeView::init(cx);
    ThreadView::init(cx);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Compose, cx| ComposeView::open(cx));
    cx.on_action(|_: &OpenSettings, cx| SettingsView::open(cx));
    cx.on_action(|_: &ManageAccounts, cx| SettingsView::open_accounts(cx));
    cx.on_action(|_: &CheckForUpdates, cx| {
        SettingsView::open_about(cx);
        AppStore::global(cx).read(cx).check_for_updates();
    });
    cx.on_action(|_: &RestartToUpdate, cx| updates::restart(cx));
    cx.on_action(|_: &ToggleTheme, cx| {
        let appearance = Theme::toggle(cx);
        AppStore::global(cx).update(cx, |store, cx| store.save_appearance(appearance, cx));
    });
    cx.on_action(|_: &Refresh, cx| {
        AppStore::global(cx).read(cx).refresh();
    });
    cx.on_action(|_: &SignIn, cx| {
        AppStore::global(cx).update(cx, |store, cx| store.start_login(None, cx));
    });
    cx.on_action(|_: &TogglePreviews, cx| {
        AppStore::global(cx).update(cx, |store, cx| {
            store.set_shows_previews(!store.shows_previews(), cx);
        });
    });
    cx.on_action(|_: &CloseWindow, cx| in_active_window(cx, Window::remove_window));
    cx.on_action(|_: &Minimize, cx| in_active_window(cx, |window| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| in_active_window(cx, |window| window.zoom_window()));
    // On Windows, GPUI panics when it is asked to hide or show other apps.
    if cx.platform_info().is_mac() {
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    }
}

fn in_active_window(cx: &mut App, f: impl FnOnce(&mut Window) + 'static) {
    cx.defer(move |cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| f(window));
        }
    });
}

#[cfg(test)]
mod tests {
    use gpui::{OperatingSystem, TestAppContext};

    use super::*;
    use crate::test_support::{memory_core, run_on, start};

    fn answers(action: &dyn Action, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| cx.is_action_available(action))
    }

    #[gpui::test]
    fn only_the_mac_can_hide_apps(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Mac, cx);
        start(cx, memory_core());
        for action in [&Hide as &dyn Action, &HideOthers, &ShowAll] {
            assert!(answers(action, cx), "{}", action.name());
        }
    }

    #[gpui::test]
    fn windows_leaves_out_what_only_a_mac_has(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Windows, cx);
        start(cx, memory_core());
        for action in [&Hide as &dyn Action, &HideOthers, &ShowAll] {
            assert!(!answers(action, cx), "{}", action.name());
        }
        for action in [&Minimize as &dyn Action, &Zoom, &Quit] {
            assert!(answers(action, cx), "{}", action.name());
        }
    }
}
