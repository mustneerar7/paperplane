use gpui::{
    Context, Div, InteractiveElement, MouseButton, Pixels, SharedString, TitlebarOptions, Window,
    point, px,
};

use crate::store::AppStore;

/// The strip along the top of the main window that holds the close buttons.
pub(crate) const TITLE_BAR_HEIGHT: Pixels = px(52.);

pub(crate) fn titlebar(title: impl Into<SharedString>) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(18.), px(18.))),
    }
}

/// Makes the element work as a title bar: dragging it moves the window. For windows opened
/// with `app_owns_titlebar_drag`, since AppKit's own title bar is shorter than ours.
pub(crate) fn moves_window(bar: Div) -> Div {
    bar.on_mouse_down(MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.titlebar_double_click();
        } else {
            window.start_window_move();
        }
    })
}

/// Tells the store when this window becomes active or stops being so. Every window's root
/// view calls it once.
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
