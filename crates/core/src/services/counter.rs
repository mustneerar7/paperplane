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
