use gpui::{Context, SharedString, TitlebarOptions, Window, point, px};

use crate::store::AppStore;

pub(crate) fn titlebar(title: impl Into<SharedString>) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(18.), px(18.))),
    }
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
