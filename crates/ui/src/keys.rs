//! Binding shortcuts, and writing them out for a tooltip or a menu.
//!
//! A shortcut is `shared` by every system, or belongs to the `mac` or to every `other` one.
//! In a shared one `secondary-` stands for Cmd on the Mac and for Ctrl elsewhere.

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, OperatingSystem, SharedString};

#[derive(Clone, Copy, PartialEq, Eq)]
enum System {
    Any,
    Mac,
    Other,
}

pub(crate) struct Shortcut {
    system: System,
    keys: &'static str,
    action: Box<dyn Action>,
    context: Option<&'static str>,
}

pub(crate) fn shared(
    keys: &'static str,
    action: impl Action,
    context: Option<&'static str>,
) -> Shortcut {
    Shortcut {
        system: System::Any,
        keys,
        action: Box::new(action),
        context,
    }
}

pub(crate) fn mac(
    keys: &'static str,
    action: impl Action,
    context: Option<&'static str>,
) -> Shortcut {
    Shortcut {
        system: System::Mac,
        ..shared(keys, action, context)
    }
}

pub(crate) fn other(
    keys: &'static str,
    action: impl Action,
    context: Option<&'static str>,
) -> Shortcut {
    Shortcut {
        system: System::Other,
        ..shared(keys, action, context)
    }
}

/// Binds those that this system has. Panics if one is misspelt.
pub(crate) fn bind(shortcuts: impl IntoIterator<Item = Shortcut>, cx: &mut App) {
    let system = if is_mac(cx) {
        System::Mac
    } else {
        System::Other
    };
    let bindings: Vec<_> = shortcuts
        .into_iter()
        .filter(|shortcut| [System::Any, system].contains(&shortcut.system))
        .map(|shortcut| load(shortcut, cx))
        .collect();
    cx.bind_keys(bindings);
}

// Not `KeyBinding::new`, which panics on `secondary-`. It also skips the keyboard's layout, and
// Windows reports Ctrl+Shift+8 as Ctrl and the character above the 8.
fn load(shortcut: Shortcut, cx: &App) -> KeyBinding {
    let Shortcut {
        keys,
        action,
        context,
        ..
    } = shortcut;
    let context = context.map(|context| {
        KeyBindingContextPredicate::parse(context)
            .expect("a valid key context")
            .into()
    });
    KeyBinding::load(keys, action, context, false, None, cx).expect("a valid shortcut")
}

fn is_mac(cx: &App) -> bool {
    cx.platform_info().os == OperatingSystem::Mac
}

/// The first shortcut bound to the action, as `⇧⌘X` on the Mac and `Ctrl+Shift+X` elsewhere.
pub(crate) fn label(action: &dyn Action, cx: &App) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let [stroke] = keymap.bindings_for_action(action).next()?.keystrokes() else {
        return None;
    };
    let held = stroke.modifiers();
    let mut key = stroke.key().to_owned();
    if let Some(first) = key.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let modifiers = [
        (held.control, "⌃", "Ctrl+"),
        (held.alt, "⌥", "Alt+"),
        (held.shift, "⇧", "Shift+"),
        (held.platform, "⌘", "Win+"),
    ];
    let mac = is_mac(cx);
    let mut label: String = modifiers
        .into_iter()
        .filter(|(held, ..)| *held)
        .map(|(_, symbol, name)| if mac { symbol } else { name })
        .collect();
    label.push_str(&key);
    Some(label)
}

/// `text`, followed by the action's shortcut if it has one.
pub(crate) fn with_label(text: &str, action: &dyn Action, cx: &App) -> SharedString {
    match label(action, cx) {
        Some(keys) => format!("{text} {keys}").into(),
        None => text.to_owned().into(),
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::actions::{OpenSettings, Refresh, SignIn};
    use crate::test_support::{memory_core, run_on, start};
    use crate::views::{Heading1, SaveFile, Strikethrough};

    const SYSTEMS: [OperatingSystem; 3] = [
        OperatingSystem::Mac,
        OperatingSystem::Windows,
        OperatingSystem::Linux,
    ];

    /// The keys, context and action of every shortcut that the app binds on `os`.
    fn keymap(os: OperatingSystem, cx: &mut TestAppContext) -> Vec<KeyBinding> {
        run_on(os, cx);
        cx.update(|cx| cx.clear_key_bindings());
        start(cx, memory_core());
        let keymap = cx.update(|cx| cx.key_bindings());
        let keymap = keymap.borrow();
        keymap.bindings().cloned().collect()
    }

    #[gpui::test]
    fn no_two_actions_share_a_shortcut(cx: &mut TestAppContext) {
        for os in SYSTEMS {
            let bindings = keymap(os, cx);
            assert!(bindings.len() > 50);
            for (ix, a) in bindings.iter().enumerate() {
                for b in &bindings[ix + 1..] {
                    let same = a.keystrokes() == b.keystrokes() && a.predicate() == b.predicate();
                    let (a, b) = (a.action().name(), b.action().name());
                    assert!(!same, "{a} and {b} have the same shortcut on {os:?}");
                }
            }
        }
    }

    #[gpui::test]
    fn only_the_mac_uses_the_cmd_or_windows_key(cx: &mut TestAppContext) {
        for os in SYSTEMS {
            let bindings = keymap(os, cx);
            let uses = |b: &KeyBinding| b.keystrokes().iter().any(|k| k.modifiers().platform);
            let uses = bindings.iter().any(uses);
            assert_eq!(uses, os == OperatingSystem::Mac, "{os:?}");
        }
    }

    #[gpui::test]
    fn labels_name_the_keys_of_the_system(cx: &mut TestAppContext) {
        let actions: [(&dyn Action, &str, &str); 4] = [
            (&Strikethrough, "⇧⌘X", "Ctrl+Shift+X"),
            (&Heading1, "⌥⌘1", "Ctrl+Alt+1"),
            (&SaveFile, "⌘S", "Ctrl+S"),
            (&OpenSettings, "⌘,", "Ctrl+,"),
        ];
        for os in [OperatingSystem::Mac, OperatingSystem::Windows] {
            keymap(os, cx);
            for (action, on_mac, elsewhere) in actions {
                let expected = if os == OperatingSystem::Mac {
                    on_mac
                } else {
                    elsewhere
                };
                let label = cx.update(|cx| label(action, cx));
                assert_eq!(label.as_deref(), Some(expected));
            }
            let text = cx.update(|cx| with_label("Sign in", &SignIn, cx));
            assert_eq!(text, "Sign in", "it has no shortcut");
        }
    }

    #[gpui::test]
    fn f5_checks_for_mail_except_on_the_mac(cx: &mut TestAppContext) {
        for os in SYSTEMS {
            let bindings = keymap(os, cx);
            let f5 = bindings.iter().find(|b| b.keystrokes()[0].key() == "f5");
            let checks = f5.is_some_and(|b| b.action().partial_eq(&Refresh));
            assert_eq!(checks, os != OperatingSystem::Mac, "{os:?}");
        }
    }
}
