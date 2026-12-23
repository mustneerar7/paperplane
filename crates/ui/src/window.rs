use std::cell::RefCell;
use std::future::poll_fn;
use std::rc::Rc;

use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    App, Context, Div, InteractiveElement, MouseButton, OperatingSystem, Pixels, SharedString,
    TitlebarOptions, Window, WindowControlArea, point, px,
};

use crate::store::AppStore;
use crate::views::{ComposeView, RootView, SettingsView, ThreadView};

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

pub(crate) fn show_on_request(requests: UnboundedReceiver<()>, cx: &mut App) {
    let requests = Rc::new(RefCell::new(requests));
    // A second start then waits for this copy to end, instead of showing it.
    cx.on_app_quit({
        let requests = requests.clone();
        move |_| {
            requests.borrow_mut().close();
            std::future::ready(())
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        while poll_fn(|cx| requests.borrow_mut().poll_next_unpin(cx))
            .await
            .is_some()
        {
            cx.update(bring_to_front);
        }
    })
    .detach();
}

fn bring_to_front(cx: &mut App) {
    let windows = cx.windows();
    let main = windows.iter().find(|w| w.downcast::<RootView>().is_some());
    // Not simply the last window, which may be the animation of a sent message.
    let other = windows.iter().rfind(|w| {
        w.downcast::<ComposeView>().is_some()
            || w.downcast::<ThreadView>().is_some()
            || w.downcast::<SettingsView>().is_some()
    });
    let Some(window) = main.or(other) else {
        return;
    };
    // The Mac needs both, and Windows ignores the first.
    cx.activate(true);
    let _ = window.update(cx, |_, window, _| window.activate_window());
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

#[cfg(test)]
mod tests {
    use futures::channel::mpsc;
    use gpui::TestAppContext;

    use super::*;
    use crate::test_support::{memory_core, start};

    #[gpui::test]
    async fn a_second_start_shows_the_main_window_or_the_newest_other(cx: &mut TestAppContext) {
        start(cx, memory_core());
        let (sender, requests) = mpsc::unbounded();
        cx.update(|cx| show_on_request(requests, cx));
        let main = cx.add_window(RootView::new);
        cx.update(SettingsView::open);
        cx.run_until_parked();
        cx.update(ComposeView::open);
        cx.run_until_parked();
        let compose = cx.windows()[2];
        let shown = |cx: &mut TestAppContext| {
            sender.unbounded_send(()).unwrap();
            cx.run_until_parked();
            cx.update(|cx| cx.active_window()).unwrap()
        };

        compose
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        assert_eq!(shown(cx), main.into());
        main.update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(shown(cx), compose);
    }

    #[gpui::test]
    async fn an_app_that_quits_takes_no_more_requests(cx: &mut TestAppContext) {
        start(cx, memory_core());
        let (sender, requests) = mpsc::unbounded();
        cx.update(|cx| show_on_request(requests, cx));
        cx.run_until_parked();
        assert!(sender.unbounded_send(()).is_ok());
        cx.quit();
        assert!(sender.unbounded_send(()).is_err());
    }
}
