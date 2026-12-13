//! `AppStore`, the app-wide UI state, with its global handle and events.
//!
//! Rule: only `apply_*` methods change fields, so every state change is easy to find.

use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Task};
use paperplane_core::{Core, CoreEvent};

use crate::bridge;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Loadable<T> {
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StoreEvent {
    Error(String),
}

pub(crate) struct AppStore {
    core: Core,
    counter: Loadable<i64>,
    _events: Task<()>,
}

impl EventEmitter<StoreEvent> for AppStore {}

/// The app-wide handle to the store. It wraps the entity, not the struct, so views can
/// `observe` and `subscribe` to it; `observe_global` would fire on any write and could not
/// carry typed events.
struct GlobalAppStore(Entity<AppStore>);

impl Global for GlobalAppStore {}

impl AppStore {
    /// Creates the store once and installs it as the app-wide global.
    pub(crate) fn init(core: Core, cx: &mut App) -> Entity<Self> {
        let store = cx.new(|cx| Self::new(core, cx));
        cx.set_global(GlobalAppStore(store.clone()));
        store
    }

    /// Drops the app-wide handle. Once the windows are gone too, GPUI frees the store and
    /// with it the UI's copy of `Core`.
    pub(crate) fn release(cx: &mut App) {
        if cx.has_global::<GlobalAppStore>() {
            cx.remove_global::<GlobalAppStore>();
        }
    }

    pub(crate) fn global(cx: &App) -> Entity<Self> {
        match cx.try_global::<GlobalAppStore>() {
            Some(global) => global.0.clone(),
            None => panic!(
                "AppStore::global called before AppStore::init; call paperplane_ui::init first"
            ),
        }
    }

    pub(crate) fn new(core: Core, cx: &mut Context<Self>) -> Self {
        // Subscribe before the first load, so no change can slip in between.
        let events = bridge::pump_events(cx, core.events());
        let store = Self {
            core,
            counter: Loadable::Loading,
            _events: events,
        };
        store.reload(cx);
        store
    }

    /// Fetches every piece of state the store holds; used at start and after a lag.
    pub(crate) fn reload(&self, cx: &mut Context<Self>) {
        bridge::run_core_with(
            cx,
            self.core.counter().get(),
            |store, result, cx| match result {
                Ok(value) => store.apply_counter(value, cx),
                Err(e) => store.apply_counter_failed(e.user_message().to_owned(), cx),
            },
        );
    }

    pub(crate) fn counter_state(&self) -> &Loadable<i64> {
        &self.counter
    }

    #[cfg(test)]
    pub(crate) fn counter(&self) -> Option<i64> {
        match self.counter {
            Loadable::Ready(value) => Some(value),
            Loadable::Loading | Loadable::Failed(_) => None,
        }
    }

    // Commands send the request and leave state alone until core answers.

    pub(crate) fn increment(&mut self, cx: &mut Context<Self>) {
        bridge::run_core(cx, self.core.counter().increment(), Self::apply_counter);
    }

    pub(crate) fn decrement(&mut self, cx: &mut Context<Self>) {
        bridge::run_core(cx, self.core.counter().decrement(), Self::apply_counter);
    }

    pub(crate) fn apply_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::CounterChanged(value) => self.apply_counter(value, cx),
        }
    }

    pub(crate) fn apply_counter(&mut self, value: i64, cx: &mut Context<Self>) {
        self.counter = Loadable::Ready(value);
        cx.notify();
    }

    pub(crate) fn apply_counter_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.counter = Loadable::Failed(message.clone());
        cx.notify();
        self.apply_error(message, cx);
    }

    pub(crate) fn apply_error(&mut self, message: String, cx: &mut Context<Self>) {
        tracing::warn!(%message, "core call failed");
        cx.emit(StoreEvent::Error(message));
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt as _;
    use gpui::TestAppContext;
    use paperplane_core::CoreError;

    use super::*;
    use crate::test_support::{FailingSettings, core_with, memory_core, start, wait_for_counter};

    #[gpui::test]
    async fn loads_the_counter_on_start(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        store.read_with(cx, |store, _| {
            assert_eq!(store.counter_state(), &Loadable::Loading);
        });
        wait_for_counter(cx, &store, 0).await;
    }

    #[gpui::test]
    async fn increment_applies_only_once_core_answers(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        wait_for_counter(cx, &store, 0).await;

        store.update(cx, |store, cx| store.increment(cx));
        store.read_with(cx, |store, _| assert_eq!(store.counter(), Some(0)));
        wait_for_counter(cx, &store, 1).await;
    }

    #[gpui::test]
    async fn changes_made_outside_the_ui_reach_the_store(cx: &mut TestAppContext) {
        let core = memory_core();
        let store = start(cx, core.clone());
        wait_for_counter(cx, &store, 0).await;

        // Straight to core, as sync will do: only the event pump can tell the store.
        assert_eq!(core.counter().increment().await.unwrap(), 1);
        wait_for_counter(cx, &store, 1).await;
    }

    #[gpui::test]
    async fn a_failed_write_reports_an_error_and_keeps_the_value(cx: &mut TestAppContext) {
        let store = start(cx, core_with(FailingSettings::writes()));
        wait_for_counter(cx, &store, 0).await;

        let mut events = cx.events::<StoreEvent, _>(&store);
        store.update(cx, |store, cx| store.increment(cx));
        let Some(StoreEvent::Error(message)) = events.next().await else {
            panic!("the store was dropped before reporting the error");
        };

        assert_eq!(message, CoreError::Storage(String::new()).user_message());
        store.read_with(cx, |store, _| assert_eq!(store.counter(), Some(0)));
    }

    #[gpui::test]
    async fn a_failed_first_load_is_shown_as_failed(cx: &mut TestAppContext) {
        let store = start(cx, core_with(FailingSettings::reads_and_writes()));
        cx.condition(&store, |store, _| {
            matches!(store.counter_state(), Loadable::Failed(_))
        })
        .await;
    }
}
