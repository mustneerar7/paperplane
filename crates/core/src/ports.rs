//! Ports: the traits core needs from the outside world, implemented by other crates.
//!
//! The traits are synchronous because Diesel and the Keychain are blocking. Services call
//! them inside `spawn_blocking`, which keeps runtime threads free. Each port is object safe,
//! and `app` hands it to core as an `Arc<dyn Trait>`.

use crate::error::CoreResult;
use crate::model::{Account, AccountId, AccountStatus, NewAccount, Secret, SettingKey};

/// Key-value storage for app settings.
pub trait SettingsRepository: Send + Sync {
    fn get(&self, key: SettingKey) -> CoreResult<Option<String>>;
    fn set(&self, key: SettingKey, value: &str) -> CoreResult<()>;
}

/// Storage for signed-in accounts.
pub trait AccountRepository: Send + Sync {
    /// Inserts the account, or updates it if the same provider and email already exist,
    /// so signing in again refreshes the stored record.
    fn insert(&self, account: &NewAccount) -> CoreResult<Account>;
    fn get(&self, id: AccountId) -> CoreResult<Option<Account>>;
    /// Every account, oldest first.
    fn list(&self) -> CoreResult<Vec<Account>>;
    /// Fails with `CoreError::NotFound` if no account has this id.
    fn update_status(&self, id: AccountId, status: AccountStatus) -> CoreResult<()>;
    /// Succeeds even if no account has this id.
    fn delete(&self, id: AccountId) -> CoreResult<()>;
}

/// The OS secret store, holding each account's refresh token. Tokens never go in SQLite.
///
/// Calls can block on a system prompt, such as a locked Keychain, so services always make
/// them inside `spawn_blocking`.
pub trait SecretStore: Send + Sync {
    fn put(&self, account: AccountId, secret: &Secret) -> CoreResult<()>;
    fn get(&self, account: AccountId) -> CoreResult<Option<Secret>>;
    fn delete(&self, account: AccountId) -> CoreResult<()>;
}
