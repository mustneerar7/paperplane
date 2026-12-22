//! Actions and their key bindings.
//!
//! An action names *what* the user wants ("refresh"), never *how* they asked (a key, a
//! click, a menu item). Keys are mapped to actions here, in one place; each view decides what
//! an action means while it has focus. So adding a menu item or a command palette later means
//! dispatching the same action, not writing new behaviour.

use gpui::{Action, App, KeyBinding, Window, actions};
use paperplane_core::LabelId;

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
    cx.bind_keys([
        // No context: fires whatever has focus.
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-1", ShowInbox, None),
        KeyBinding::new("cmd-2", ShowSent, None),
        KeyBinding::new("cmd-3", ShowImportant, None),
        KeyBinding::new("cmd-4", ShowDrafts, None),
        KeyBinding::new("cmd-shift-l", ToggleTheme, None),
        KeyBinding::new("cmd-n", Compose, None),
        KeyBinding::new("cmd-r", Refresh, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
    ]);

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
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
}

fn in_active_window(cx: &mut App, f: impl FnOnce(&mut Window) + 'static) {
    cx.defer(move |cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| f(window));
        }
    });
}
