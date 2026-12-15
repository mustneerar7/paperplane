//! Paperplane UI: GPUI views and the app-wide store.
//!
//! Layer rule: the UI depends on core alone and never learns that SQLite exists.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod actions;
mod bridge;
mod store;
#[cfg(test)]
mod test_support;
mod theme;
mod views;

use gpui::{
    App, AppContext, Bounds, Menu, MenuItem, TaskExt as _, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use paperplane_core::Core;

use crate::actions::{Quit, SignIn};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::RootView;

pub fn init(cx: &mut App, core: Core) {
    cx.set_global(Theme::light());
    actions::init(cx);
    AppStore::init(core, cx);
}

/// Starts GPUI, opens the main window and blocks until the user quits.
pub fn run(core: Core) {
    gpui_platform::application().run(move |cx: &mut App| {
        init(cx, core);

        cx.set_menus([Menu {
            name: "Paperplane".into(),
            items: vec![
                MenuItem::action("Sign In with Google…", SignIn),
                MenuItem::separator(),
                MenuItem::action("Quit Paperplane", Quit),
            ],
            disabled: false,
        }]);

        // Closing the last window quits, as most single-window macOS apps do.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // On macOS `run` never returns: AppKit ends the process right after GPUI's quit
        // hooks. So core is shut down here, not after `run`. Releasing the store frees the
        // last `Core` clone once GPUI drops the windows, and the runtime's drop then gives
        // in-flight writes up to its timeout to finish.
        cx.on_app_quit(|cx| {
            AppStore::release(cx);
            async {}
        })
        .detach();

        let min_size = size(px(973.), px(600.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, min_size, cx))),
            window_min_size: Some(min_size),
            titlebar: Some(TitlebarOptions {
                title: Some("Paperplane".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        // RootView::new focuses the counter, so the arrow keys work straight away.
        cx.open_window(options, |window, cx| cx.new(|cx| RootView::new(window, cx)))
            .detach_and_log_err(cx);

        cx.activate(true);
    });
}
