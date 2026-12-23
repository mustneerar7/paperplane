use gpui::{
    App, Hsla, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, WindowControlArea, div, px, rgb, white,
};

use super::icon::{IconName, icon};
use crate::theme::Theme;
use crate::views::layout::h_flex;
use crate::window::{CONTROL_WIDTH, TITLE_BAR_HEIGHT, controls_width};

/// The buttons that minimize, maximize and close the window, on systems where we draw them.
/// Every window's root view has them as its last child, so they lie over the page.
pub(crate) fn window_controls(window: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
    if controls_width(window, cx) == px(0.) {
        return None;
    }
    let theme = *Theme::get(cx);
    let color = if window.is_window_active() {
        theme.text
    } else {
        theme.text_muted
    };
    let (hover, pressed) = (theme.surface_hover, theme.surface_active);
    let (maximize, maximize_icon) = if window.is_maximized() {
        ("window-restore", IconName::WindowRestore)
    } else {
        ("window-maximize", IconName::WindowMaximize)
    };
    let button = |name: &'static str, mark, area, hover: Hsla, pressed: Hsla, lit: Hsla| {
        // No `on_click`: GPUI tells Windows which button this is, and then does its work.
        div()
            .id(name)
            .debug_selector(|| name.to_owned())
            .group(name)
            .window_control_area(area)
            // Or the bar behind it is found first, and a click moves the window.
            .occlude()
            .w(CONTROL_WIDTH)
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .child(icon(mark, px(10.), color).group_hover(name, move |style| style.text_color(lit)))
    };
    let (red, dark_red) = (rgb(0xc42b1c).into(), rgb(0xa92518).into());
    Some(
        h_flex()
            .absolute()
            .top_0()
            .right_0()
            .h(TITLE_BAR_HEIGHT)
            .child(button(
                "window-minimize",
                IconName::WindowMinimize,
                WindowControlArea::Min,
                hover,
                pressed,
                theme.text,
            ))
            .child(button(
                maximize,
                maximize_icon,
                WindowControlArea::Max,
                hover,
                pressed,
                theme.text,
            ))
            .child(button(
                "window-close",
                IconName::WindowClose,
                WindowControlArea::Close,
                red,
                dark_red,
                white(),
            )),
    )
}

#[cfg(test)]
mod tests {
    use gpui::{
        AnyWindowHandle, OperatingSystem, Pixels, Size, TestAppContext, VisualTestContext, size,
    };

    use super::*;
    use crate::actions::OpenSettings;
    use crate::store::AppStore;
    use crate::test_support::{core_with_mail, inbox_message, run_on, start, wait_for_threads};
    use crate::views::RootView;
    use crate::views::compose::ComposeView;

    const BUTTONS: [&str; 3] = ["window-minimize", "window-maximize", "window-close"];

    /// The buttons of the window that is shown, checked to be all there or all missing.
    fn has_buttons(cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        let shown = BUTTONS.map(|name| cx.debug_bounds(name).is_some());
        assert!(shown.iter().all(|s| *s == shown[0]), "{shown:?}");
        shown[0]
    }

    /// Opens the main window, Settings and a compose window, in this order.
    async fn open_windows(cx: &mut TestAppContext) -> Vec<AnyWindowHandle> {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        cx.add_window(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.update(|cx| cx.dispatch_action(&OpenSettings));
        cx.run_until_parked();
        cx.update(ComposeView::open);
        cx.run_until_parked();
        let windows = cx.windows();
        assert_eq!(windows.len(), 3);
        windows
    }

    #[gpui::test]
    async fn on_windows_every_window_has_its_buttons_in_the_corner(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Windows, cx);
        for window in open_windows(cx).await {
            let cx = &mut VisualTestContext::from_window(window, cx);
            assert!(has_buttons(cx));
            let right = cx.update(|window, _| window.viewport_size().width);
            for (name, from_right) in BUTTONS.into_iter().zip([3., 2., 1.]) {
                let button = cx.debug_bounds(name).unwrap();
                assert_eq!(button.left(), right - CONTROL_WIDTH * from_right);
                assert_eq!(button.top(), px(0.));
                assert_eq!(button.size, size(CONTROL_WIDTH, TITLE_BAR_HEIGHT));
            }

            cx.update(|window, _| window.toggle_fullscreen());
            cx.update(|window, _| window.refresh());
            assert!(!has_buttons(cx), "a full screen window has none");
        }
    }

    #[gpui::test]
    async fn the_mac_draws_its_own_buttons(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Mac, cx);
        for window in open_windows(cx).await {
            assert!(!has_buttons(&mut VisualTestContext::from_window(
                window, cx
            )));
        }
    }

    #[gpui::test]
    async fn the_buttons_are_there_while_the_accounts_load(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Windows, cx);
        let window = open_windows(cx).await[0];
        let cx = &mut VisualTestContext::from_window(window, cx);
        cx.update(|_, cx| AppStore::global(cx).update(cx, AppStore::load_accounts_forever));
        assert!(has_buttons(cx));
        assert!(cx.debug_bounds("compose").is_none(), "it is still loading");
    }

    #[gpui::test]
    async fn nothing_in_a_bar_lies_under_the_buttons(cx: &mut TestAppContext) {
        run_on(OperatingSystem::Windows, cx);
        let smallest: [(Size<Pixels>, &[&str]); 3] = [
            (size(px(973.), px(600.)), &["toggle-theme", "list-options"]),
            (size(px(640.), px(450.)), &["settings-about"]),
            (size(px(480.), px(360.)), &["send"]),
        ];
        for (window, (size, last)) in open_windows(cx).await.into_iter().zip(smallest) {
            let cx = &mut VisualTestContext::from_window(window, cx);
            cx.simulate_resize(size);
            cx.run_until_parked();
            let buttons = cx.debug_bounds("window-minimize").unwrap().left();
            for name in last {
                assert!(
                    cx.debug_bounds(name).expect(name).right() <= buttons,
                    "{name}"
                );
            }
        }
    }
}
