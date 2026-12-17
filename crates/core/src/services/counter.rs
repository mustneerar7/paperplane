//! The M0 counter: a stand-in for mail data that goes through every layer.

use std::sync::{Mutex, PoisonError};

use crate::error::CoreResult;
use crate::events::CoreEvent;
use crate::model::SettingKey;
use crate::ports::SettingsRepository;
use crate::runtime::CoreTask;
use crate::{Inner, events::EventBus};

/// Reads and changes the persisted counter; get one from [`crate::Core::counter`].
#[derive(Debug, Clone, Copy)]
pub struct CounterService<'a> {
    inner: &'a Inner,
}

impl<'a> CounterService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    pub fn get(&self) -> CoreTask<i64> {
        let settings = self.inner.settings.clone();
        self.inner.runtime.spawn_blocking(move || read(&*settings))
    }

    pub fn increment(&self) -> CoreTask<i64> {
        self.change(1)
    }

    pub fn decrement(&self) -> CoreTask<i64> {
        self.change(-1)
    }

    fn change(&self, delta: i64) -> CoreTask<i64> {
        let settings = self.inner.settings.clone();
        let bus = self.inner.bus.clone();
        let lock = self.inner.counter_lock.clone();
        self.inner
            .runtime
            .spawn_blocking(move || apply(&*settings, &bus, &lock, delta))
    }
}

fn read(settings: &dyn SettingsRepository) -> CoreResult<i64> {
    let Some(raw) = settings.get(SettingKey::Counter)? else {
        return Ok(0);
    };
    match raw.parse() {
        Ok(value) => Ok(value),
        Err(e) => {
            tracing::warn!(%raw, error = %e, "stored counter is not a number; resetting to 0");
            Ok(0)
        }
    }
}

/// Read, add and write under one lock so two clicks cannot lose an update.
fn apply(
    settings: &dyn SettingsRepository,
    bus: &EventBus,
    lock: &Mutex<()>,
    delta: i64,
) -> CoreResult<i64> {
    // The lock guards no data, so a poisoned lock is still safe to use.
    let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let new = read(settings)?.saturating_add(delta);
    settings.set(SettingKey::Counter, &new.to_string())?;
    // Emit only after the write succeeded, and under the lock so events stay in write order.
    bus.emit(CoreEvent::CounterChanged(new));
    Ok(new)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures::FutureExt;
    use futures::executor::block_on;
    use futures::future::join_all;

    use crate::test_support::{
        InMemoryAccounts, InMemoryCompose, InMemoryMail, InMemorySecretStore, InMemorySettings,
        InMemorySyncState,
    };
    use crate::{Core, CoreBuilder, CoreRuntime};

    use super::*;

    fn core() -> (Core, Arc<InMemorySettings>) {
        let settings = Arc::new(InMemorySettings::new());
        let core = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(settings.clone())
            .accounts(Arc::new(InMemoryAccounts::new()))
            .mail(Arc::new(InMemoryMail::new()))
            .compose(Arc::new(InMemoryCompose::new()))
            .sync_state(Arc::new(InMemorySyncState::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .build()
            .unwrap();
        (core, settings)
    }

    #[test]
    fn starts_at_zero_with_empty_settings() {
        let (core, _) = core();
        assert_eq!(block_on(core.counter().get()), Ok(0));
    }

    #[test]
    fn increment_then_decrement_gives_back_start() {
        let (core, settings) = core();
        settings.set(SettingKey::Counter, "5").unwrap();
        assert_eq!(block_on(core.counter().increment()), Ok(6));
        assert_eq!(block_on(core.counter().decrement()), Ok(5));
        assert_eq!(settings.get(SettingKey::Counter), Ok(Some("5".to_owned())));
    }

    #[test]
    fn concurrent_increments_lose_no_updates() {
        let (core, _) = core();
        let tasks: Vec<_> = (0..100).map(|_| core.counter().increment()).collect();
        for result in block_on(join_all(tasks)) {
            assert!(result.is_ok());
        }
        assert_eq!(block_on(core.counter().get()), Ok(100));
    }

    #[test]
    fn every_change_emits_exactly_one_event_with_new_value() {
        let (core, _) = core();
        let mut events = core.events();
        let values = [
            block_on(core.counter().increment()),
            block_on(core.counter().increment()),
            block_on(core.counter().decrement()),
        ];
        assert_eq!(values, [Ok(1), Ok(2), Ok(1)]);
        for expected in [1, 2, 1] {
            assert_eq!(
                block_on(events.recv()),
                Ok(CoreEvent::CounterChanged(expected))
            );
        }
        assert!(
            events.recv().now_or_never().is_none(),
            "unexpected extra event"
        );
    }

    #[test]
    fn reads_emit_no_events() {
        let (core, _) = core();
        let mut events = core.events();
        assert_eq!(block_on(core.counter().get()), Ok(0));
        assert!(events.recv().now_or_never().is_none());
    }

    #[test]
    fn corrupt_stored_value_resets_to_zero() {
        let (core, settings) = core();
        settings.set(SettingKey::Counter, "not-a-number").unwrap();
        assert_eq!(block_on(core.counter().get()), Ok(0));
        assert_eq!(block_on(core.counter().increment()), Ok(1));
    }
}
