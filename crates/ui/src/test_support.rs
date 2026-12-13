//! Shared setup for the UI tests.

use std::sync::Arc;

use gpui::{Entity, TestAppContext};
use paperplane_core::test_support::InMemorySettings;
use paperplane_core::{
    Core, CoreBuilder, CoreError, CoreResult, CoreRuntime, SettingKey, SettingsRepository,
};

use crate::store::AppStore;

pub(crate) fn memory_core() -> Core {
    core_with(InMemorySettings::new())
}

pub(crate) fn core_with(settings: impl SettingsRepository + 'static) -> Core {
    CoreBuilder::new(CoreRuntime::new().unwrap())
        .settings(Arc::new(settings))
        .build()
        .unwrap()
}

/// Runs `paperplane_ui::init` around `core` and returns the store.
pub(crate) fn start(cx: &mut TestAppContext, core: Core) -> Entity<AppStore> {
    // Core answers from real tokio threads. Without this, GPUI's deterministic test
    // executor panics when a wake-up arrives that it did not schedule itself.
    cx.executor().allow_parking();
    cx.update(|cx| {
        crate::init(cx, core);
        AppStore::global(cx)
    })
}

/// Waits until the store holds `value`. `run_until_parked` alone is not enough: it does not
/// wait for answers that are still on core's threads.
pub(crate) async fn wait_for_counter(
    cx: &mut TestAppContext,
    store: &Entity<AppStore>,
    value: i64,
) {
    cx.condition(store, |store, _| store.counter() == Some(value))
        .await;
}

/// Settings that fail every write, and optionally every read.
pub(crate) struct FailingSettings {
    inner: InMemorySettings,
    fail_reads: bool,
}

impl FailingSettings {
    pub(crate) fn writes() -> Self {
        Self {
            inner: InMemorySettings::new(),
            fail_reads: false,
        }
    }

    pub(crate) fn reads_and_writes() -> Self {
        Self {
            inner: InMemorySettings::new(),
            fail_reads: true,
        }
    }
}

impl SettingsRepository for FailingSettings {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>> {
        if self.fail_reads {
            return Err(CoreError::Storage("test: read failed".into()));
        }
        self.inner.get(key)
    }

    fn set(&self, _key: SettingKey, _value: &str) -> CoreResult<()> {
        Err(CoreError::Storage("test: write failed".into()))
    }
}
