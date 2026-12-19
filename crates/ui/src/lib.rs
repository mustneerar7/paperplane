//! Paperplane UI: GPUI views and the app-wide store.
//!
//! Layer rule: the UI depends on core alone and never learns that SQLite exists.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod actions;
mod assets;
mod bridge;
mod dates;
mod file_size;
mod html;
mod store;
#[cfg(test)]
mod test_support;
mod theme;
mod views;
mod window;

use gpui::{
    App, AppContext, Application, Bounds, Menu, MenuItem, TaskExt as _, WindowBounds,
    WindowOptions, px, size,
};
use paperplane_core::{Appearance, Core};

use crate::actions::{AttachFiles, Compose, OpenSettings, Quit, Refresh, SignIn};
use crate::assets::Assets;
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::{ComposeView, RootView};

pub fn init(cx: &mut App, core: Core) {
    assets::load_fonts(cx);
    let appearance = saved_appearance(&core).unwrap_or_else(|| Theme::system_appearance(cx));
    cx.set_global(Theme::new(appearance));
    actions::init(cx);
    AppStore::init(core, cx);
}

// Blocks on one settings read so the first frame already has the right theme; loading it
// later would flash the system theme first.
fn saved_appearance(core: &Core) -> Option<Appearance> {
    match futures::executor::block_on(core.preferences().appearance()) {
        Ok(appearance) => appearance,
        Err(error) => {
            tracing::warn!(%error, "could not read the saved appearance; following the system");
            None
        }
    }
}

/// Starts GPUI, opens the main window and blocks until the user quits.
pub fn run(core: Core) {
    // With accessibility on, GPUI 0.3 crashes the app in AppKit when a window closes itself, as
    // the compose window does after sending. See docs/spec/decisions.md.
    Application::new_inaccessible(gpui_platform::current_platform(false))
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            init(cx, core);

            cx.set_menus([Menu {
                name: "Paperplane".into(),
                items: vec![
                    MenuItem::action("Settings…", OpenSettings),
                    MenuItem::separator(),
                    MenuItem::action("New Message", Compose),
                    MenuItem::action("Attach Files…", AttachFiles),
                    MenuItem::action("Check for New Mail", Refresh),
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
                ComposeView::save_all(cx);
                AppStore::release(cx);
                async {}
            })
            .detach();

            let min_size = size(px(973.), px(600.));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, min_size, cx))),
                window_min_size: Some(min_size),
                titlebar: Some(window::titlebar("Paperplane")),
                app_owns_titlebar_drag: true,
                ..Default::default()
            };
            cx.open_window(options, |window, cx| cx.new(|cx| RootView::new(window, cx)))
                .detach_and_log_err(cx);

            cx.activate(true);
        });
}
