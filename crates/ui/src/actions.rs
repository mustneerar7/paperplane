//! Actions and their key bindings.
//!
//! An action names *what* the user wants ("increment"), never *how* they asked (a key, a
//! click, a menu item). Keys are mapped to actions here, in one place; each view decides what
//! an action means while it has focus. So adding a menu item or a command palette later means
//! dispatching the same action, not writing new behaviour.

use gpui::{App, KeyBinding, actions};

actions!(paperplane, [Increment, Decrement, Quit]);

pub(crate) const COUNTER_CONTEXT: &str = "Counter";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Increment, Some(COUNTER_CONTEXT)),
        KeyBinding::new("down", Decrement, Some(COUNTER_CONTEXT)),
        KeyBinding::new("cmd-=", Increment, Some(COUNTER_CONTEXT)),
        KeyBinding::new("cmd--", Decrement, Some(COUNTER_CONTEXT)),
        // No context: fires whatever has focus.
        KeyBinding::new("cmd-q", Quit, None),
    ]);

    cx.on_action(|_: &Quit, cx| cx.quit());
}
