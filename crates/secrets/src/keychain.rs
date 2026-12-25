//! `KeychainSecretStore`: core's `SecretStore` on the macOS Keychain, through `keyring`.
//!
//! keyring errors are only ever logged with `Display`: the `Debug` of some variants holds
//! the raw secret bytes.

use keyring::{Entry, Error};
use paperplane_core::{AccountId, CoreError, CoreResult, Secret, SecretStore};

/// The Keychain service every entry is filed under, matching the app's bundle id.
const SERVICE: &str = "dev.paperplane.Paperplane";

#[derive(Debug, Clone)]
pub struct KeychainSecretStore {
    pub(crate) service: String,
}

impl KeychainSecretStore {
    pub fn new() -> Self {
        Self::with_service(SERVICE)
    }

    /// Files entries under another service, so manual tests keep apart from the app's.
    pub fn with_service(service: &str) -> Self {
        Self {
            service: service.to_owned(),
        }
    }

    fn entry(&self, account: AccountId) -> Result<Entry, Error> {
        Entry::new(&self.service, &user(account))
    }
}

impl Default for KeychainSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeychainSecretStore {
    fn put(&self, account: AccountId, secret: &Secret) -> CoreResult<()> {
        self.entry(account)
            .and_then(|entry| entry.set_password(secret.expose()))
            .map_err(|e| keychain_error("save", account, &e))?;
        tracing::debug!(account = account.get(), "saved the secret to the Keychain");
        Ok(())
    }

    fn get(&self, account: AccountId) -> CoreResult<Option<Secret>> {
        match self.entry(account).and_then(|entry| entry.get_password()) {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(keychain_error("read", account, &e)),
        }
    }

    #[cfg(target_os = "macos")]
    fn delete(&self, account: AccountId) -> CoreResult<()> {
        self.delete_from_any_build(account).map_err(|e| {
            let e = Error::PlatformFailure(Box::new(e));
            keychain_error("delete", account, &e)
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn delete(&self, account: AccountId) -> CoreResult<()> {
        match self
            .entry(account)
            .and_then(|entry| entry.delete_credential())
        {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error("delete", account, &e)),
        }
    }
}

/// The Keychain account name for an account's refresh token.
pub(crate) fn user(account: AccountId) -> String {
    format!("account:{}:refresh", account.get())
}

fn keychain_error(action: &str, account: AccountId, e: &Error) -> CoreError {
    tracing::error!(account = account.get(), error = %e, "could not {action} a Keychain secret");
    CoreError::Secrets(format!("could not {action} the Keychain entry: {e}"))
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn entries_are_named_per_account() {
        assert_eq!(user(AccountId::new(42)), "account:42:refresh");
    }

    #[test]
    fn errors_never_carry_the_secret_bytes() {
        let e = Error::BadEncoding(b"1//refresh-token".to_vec());
        let error = keychain_error("read", AccountId::new(1), &e);
        let CoreError::Secrets(message) = &error else {
            panic!("expected a Secrets error, got {error:?}");
        };
        assert!(!message.contains("refresh-token"), "{message}");
    }

    /// Run by hand to check the real Keychain. It writes under a separate test service and
    /// deletes what it wrote: `cargo test -p paperplane-secrets -- --ignored`
    #[test]
    #[ignore = "writes to the real macOS Keychain"]
    fn manual_keychain_round_trip() {
        let store = KeychainSecretStore::with_service("dev.paperplane.Paperplane.tests");
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let account = AccountId::new(i64::from(nanos));

        assert_eq!(store.get(account).unwrap(), None);
        store.put(account, &Secret::new("first")).unwrap();
        assert_eq!(store.get(account).unwrap(), Some(Secret::new("first")));
        store.put(account, &Secret::new("second")).unwrap();
        assert_eq!(store.get(account).unwrap(), Some(Secret::new("second")));
        store.delete(account).unwrap();
        store.delete(account).unwrap();
        assert_eq!(store.get(account).unwrap(), None);
    }
}
