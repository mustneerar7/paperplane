//! In-memory fakes of the ports, for tests in core and in other crates.
//!
//! Enabled by the `test-support` feature, and always on in core's own tests.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::error::CoreResult;
use crate::model::{AccountId, Secret, SettingKey};
use crate::ports::{SecretStore, SettingsRepository};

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

/// A [`SecretStore`] backed by a `HashMap`, so tests never touch the real Keychain.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    secrets: Mutex<HashMap<AccountId, Secret>>,
}

impl InMemorySecretStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn secrets(&self) -> MutexGuard<'_, HashMap<AccountId, Secret>> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for InMemorySecretStore {
    fn put(&self, account: AccountId, secret: &Secret) -> CoreResult<()> {
        self.secrets().insert(account, secret.clone());
        Ok(())
    }

    fn get(&self, account: AccountId) -> CoreResult<Option<Secret>> {
        Ok(self.secrets().get(&account).cloned())
    }

    fn delete(&self, account: AccountId) -> CoreResult<()> {
        self.secrets().remove(&account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_round_trip_per_account() {
        let store = InMemorySecretStore::new();
        let (a, b) = (AccountId::new(1), AccountId::new(2));
        store.put(a, &Secret::new("first")).unwrap();
        store.put(b, &Secret::new("other")).unwrap();
        store.put(a, &Secret::new("replaced")).unwrap();

        assert_eq!(store.get(a).unwrap(), Some(Secret::new("replaced")));
        assert_eq!(store.get(b).unwrap(), Some(Secret::new("other")));
        assert_eq!(store.get(AccountId::new(3)).unwrap(), None);
    }

    #[test]
    fn delete_removes_and_tolerates_a_missing_secret() {
        let store = InMemorySecretStore::new();
        let a = AccountId::new(1);
        store.put(a, &Secret::new("token")).unwrap();
        store.delete(a).unwrap();
        store.delete(a).unwrap();
        assert_eq!(store.get(a).unwrap(), None);
    }
}
