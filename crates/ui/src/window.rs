use gpui::{
    App, Context, Div, InteractiveElement, MouseButton, OperatingSystem, Pixels, SharedString,
    TitlebarOptions, Window, WindowControlArea, point, px,
};

use crate::store::AppStore;

pub(crate) const TITLE_BAR_HEIGHT: Pixels = px(52.);
pub(crate) const CONTROL_WIDTH: Pixels = px(46.);

pub(crate) fn titlebar(title: impl Into<SharedString>) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(18.), px(18.))),
    }
}

pub(crate) fn is_windows(cx: &App) -> bool {
    cx.platform_info().os == OperatingSystem::Windows
}

pub(crate) fn controls_width(window: &Window, cx: &App) -> Pixels {
    if is_windows(cx) && !window.is_fullscreen() {
        CONTROL_WIDTH * 3.
    } else {
        px(0.)
    }
}

pub(crate) fn moves_window(bar: Div, cx: &App) -> Div {
    if is_windows(cx) {
        // Windows moves and snaps it itself, and maximizes it on a double click.
        return bar.window_control_area(WindowControlArea::Drag);
    }
    bar.on_mouse_down(MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    })
}

pub(crate) fn report_focus<V: 'static>(window: &mut Window, cx: &mut Context<V>) {
    let store = AppStore::global(cx).downgrade();
    cx.observe_window_activation(window, move |_, window, cx| {
        let (id, active) = (
            window.window_handle().window_id(),
            window.is_window_active(),
        );
        let _ = store.update(cx, |store, _| store.set_window_active(id, active));
    })
    .detach();
}
