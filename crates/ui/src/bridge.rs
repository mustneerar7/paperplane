//! Helpers that await core tasks from GPUI and apply the results to the store.

use gpui::{Context, Task};
use paperplane_core::{CoreResult, CoreTask, EventReceiver, EventRecvError};

use crate::store::AppStore;

/// Awaits `task` on GPUI's executor, then applies the result to the store.
///
/// `Ok` goes to `on_ok`; `Err` becomes a user-facing message through `apply_error`.
pub(crate) fn run_core<T: 'static>(
    cx: &mut Context<AppStore>,
    task: CoreTask<T>,
    on_ok: impl FnOnce(&mut AppStore, T, &mut Context<AppStore>) + 'static,
) {
    run_core_with(cx, task, |store: &mut AppStore, result, cx| match result {
        Ok(value) => on_ok(store, value, cx),
        Err(e) => store.apply_error(e.user_message().to_owned(), cx),
    })
    .detach();
}

/// Like [`run_core`], for any entity and for callers that handle the error themselves.
/// Dropping the returned task cancels the work.
pub(crate) fn run_core_with<V: 'static, T: 'static>(
    cx: &mut Context<V>,
    task: CoreTask<T>,
    on_result: impl FnOnce(&mut V, CoreResult<T>, &mut Context<V>) + 'static,
) -> Task<()> {
    cx.spawn(async move |entity, cx| {
        let result = task.await;
        // If the entity is gone, the window closed and nobody needs the answer.
        let _ = entity.update(cx, |entity, cx| on_result(entity, result, cx));
    })
}

/// Feeds core events into the store until core closes the bus or the store is dropped.
///
/// The store keeps the returned task; dropping it stops the pump.
pub(crate) fn pump_events(cx: &mut Context<AppStore>, mut events: EventReceiver) -> Task<()> {
    cx.spawn(async move |store, cx| {
        loop {
            let applied = match events.recv().await {
                Ok(event) => store.update(cx, |store, cx| store.apply_core_event(event, cx)),
                // Missed events can't be replayed, so reload everything instead.
                Err(EventRecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "UI fell behind core events; reloading");
                    store.update(cx, |store, cx| store.reload(cx))
                }
                Err(EventRecvError::Closed) => break,
            };
            if applied.is_err() {
                break;
            }
        }
    })
}
