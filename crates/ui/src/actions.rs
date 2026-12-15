//! Actions and their key bindings.
//!
//! An action names *what* the user wants ("increment"), never *how* they asked (a key, a
//! click, a menu item). Keys are mapped to actions here, in one place; each view decides what
//! an action means while it has focus. So adding a menu item or a command palette later means
//! dispatching the same action, not writing new behaviour.

use gpui::{App, KeyBinding, actions};

use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::ComposeView;

actions!(
    paperplane,
    [
        Increment,
        Decrement,
        SignIn,
        CancelSignIn,
        Quit,
        ShowInbox,
        ShowSent,
        ShowImportant,
        ShowDrafts,
        ShowAccounts,
        ToggleTheme,
        Compose,
        Refresh,
    ]
);

pub(crate) const COUNTER_CONTEXT: &str = "Counter";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Increment, Some(COUNTER_CONTEXT)),
        KeyBinding::new("down", Decrement, Some(COUNTER_CONTEXT)),
        KeyBinding::new("cmd-=", Increment, Some(COUNTER_CONTEXT)),
        KeyBinding::new("cmd--", Decrement, Some(COUNTER_CONTEXT)),
        // No context: fires whatever has focus.
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-1", ShowInbox, None),
        KeyBinding::new("cmd-2", ShowSent, None),
        KeyBinding::new("cmd-3", ShowImportant, None),
        KeyBinding::new("cmd-4", ShowDrafts, None),
        KeyBinding::new("cmd-5", ShowAccounts, None),
        KeyBinding::new("cmd-shift-l", ToggleTheme, None),
        KeyBinding::new("cmd-n", Compose, None),
        KeyBinding::new("cmd-r", Refresh, None),
    ]);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Compose, cx| ComposeView::open(cx));
    cx.on_action(|_: &ToggleTheme, cx| {
        let appearance = Theme::toggle(cx);
        AppStore::global(cx).update(cx, |store, cx| store.save_appearance(appearance, cx));
    });
    cx.on_action(|_: &Refresh, cx| {
        AppStore::global(cx).update(cx, |store, cx| store.refresh(cx));
    });
    cx.on_action(|_: &SignIn, cx| {
        AppStore::global(cx).update(cx, |store, cx| store.start_login(None, cx));
    });
    cx.on_action(|_: &CancelSignIn, cx| {
        AppStore::global(cx).update(cx, |store, cx| store.cancel_login(cx));
    });
}
