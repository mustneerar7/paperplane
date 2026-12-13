//! In-memory fakes of the ports, for tests in core and in other crates.
//!
//! Enabled by the `test-support` feature, and always on in core's own tests.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::error::CoreResult;
use crate::model::SettingKey;
use crate::ports::SettingsRepository;

/// A [`SettingsRepository`] backed by a `HashMap`.
#[derive(Debug, Default)]
pub struct InMemorySettings {
    values: Mutex<HashMap<SettingKey, String>>,
}

impl InMemorySettings {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn values(&self) -> MutexGuard<'_, HashMap<SettingKey, String>> {
        // A panic in another test thread must not cascade, so ignore poisoning.
        self.values.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SettingsRepository for InMemorySettings {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>> {
        Ok(self.values().get(&key).cloned())
    }

    fn set(&self, key: SettingKey, value: &str) -> CoreResult<()> {
        self.values().insert(key, value.to_owned());
        Ok(())
    }
}
