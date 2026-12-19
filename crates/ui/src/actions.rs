//! Actions and their key bindings.
//!
//! An action names *what* the user wants ("refresh"), never *how* they asked (a key, a
//! click, a menu item). Keys are mapped to actions here, in one place; each view decides what
//! an action means while it has focus. So adding a menu item or a command palette later means
//! dispatching the same action, not writing new behaviour.

use gpui::{App, KeyBinding, actions};

use crate::store::AppStore;
use crate::theme::Theme;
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
        AttachFiles,
        OpenSettings,
        Refresh,
    ]
);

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
    ]);

    TextInput::init(cx);
    RichEditor::init(cx);
    RecipientInput::init(cx);
    ComposeView::init(cx);
    ThreadView::init(cx);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Compose, cx| ComposeView::open(cx));
    cx.on_action(|_: &OpenSettings, cx| SettingsView::open(cx));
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
}
