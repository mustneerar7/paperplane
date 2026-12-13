//! Ports: the traits core needs from the outside world, implemented by other crates.
//!
//! The traits are synchronous because Diesel and the Keychain are blocking. Services call
//! them inside `spawn_blocking`, which keeps runtime threads free. Each port is object safe,
//! and `app` hands it to core as an `Arc<dyn Trait>`.

use crate::error::CoreResult;
use crate::model::SettingKey;

/// Key-value storage for app settings.
pub trait SettingsRepository: Send + Sync {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>>;
    fn set(&self, key: SettingKey, value: &str) -> CoreResult<()>;
}
