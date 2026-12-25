//! Hands the sign-ins from one version of the app to the next.
//!
//! The Keychain lets only the exact build that saved a secret read it, unless Apple issued the
//! app's certificate. Any build may delete it and save it again, though.

use paperplane_core::{AccountId, CoreError, CoreResult, Secret, SecretStore as _};
use security_framework::base::Error;
use security_framework::item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult};
use security_framework::os::macos::keychain::SecKeychain;

use crate::KeychainSecretStore;
use crate::keychain::user;

impl KeychainSecretStore {
    /// The sign-ins that this build can read, for [`Self::take_over`] of another one. Asks the
    /// user for nothing: the new version does that for a sign-in that is missing here.
    pub fn hand_over(&self) -> String {
        let _quiet = SecKeychain::disable_user_interaction();
        let accounts = self.saved_accounts().unwrap_or_else(|error| {
            tracing::warn!(%error, "could not list the sign-ins");
            vec![]
        });
        let lines = accounts.into_iter().filter_map(|account| {
            let secret = self.get(account).ok()??;
            Some(format!("{} {}\n", account.get(), secret.expose()))
        });
        lines.collect()
    }

    /// Saves the sign-ins as this build's own.
    pub fn take_over(&self, sign_ins: &str) -> CoreResult<()> {
        let _quiet = SecKeychain::disable_user_interaction();
        for line in sign_ins.lines() {
            // The line itself must not end up in an error.
            let broken = || CoreError::Secrets("a sign-in could not be read".to_owned());
            let (account, secret) = line.split_once(' ').ok_or_else(broken)?;
            let account = AccountId::new(account.parse().map_err(|_| broken())?);
            let secret = Secret::new(secret);
            self.delete(account)?;
            self.put(account, &secret)?;
            if self.get(account)?.as_ref() != Some(&secret) {
                return Err(CoreError::Secrets("a sign-in was not saved".to_owned()));
            }
        }
        Ok(())
    }

    /// keyring deletes in a way that macOS allows only the build that saved the secret.
    pub(crate) fn delete_from_any_build(&self, account: AccountId) -> Result<(), Error> {
        const NOT_ALLOWED: i32 = -25244;
        let find = || self.find(|search| search.account(&user(account)).load_refs(true));
        for item in find()? {
            if let SearchResult::Ref(Reference::KeychainItem(item)) = item {
                item.delete();
            }
        }
        // `delete` does not say whether it worked.
        if find()?.is_empty() {
            Ok(())
        } else {
            Err(Error::from_code(NOT_ALLOWED))
        }
    }

    fn find(
        &self,
        options: impl FnOnce(&mut ItemSearchOptions) -> &mut ItemSearchOptions,
    ) -> Result<Vec<SearchResult>, Error> {
        const NOTHING_FOUND: i32 = -25300;
        let mut search = ItemSearchOptions::new();
        search
            .class(ItemClass::generic_password())
            .service(&self.service)
            .limit(Limit::All);
        match options(&mut search).search() {
            Err(error) if error.code() == NOTHING_FOUND => Ok(vec![]),
            found => found,
        }
    }

    fn saved_accounts(&self) -> Result<Vec<AccountId>, Error> {
        let found = self.find(|search| search.load_attributes(true))?;
        let accounts = found.iter().filter_map(|item| {
            let name = item.simplify_dict()?.remove("acct")?;
            let id = name.split(':').nth(1)?.parse().ok()?;
            Some(AccountId::new(id)).filter(|account| user(*account) == name)
        });
        Ok(accounts.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_line_is_refused_without_repeating_it() {
        let store = KeychainSecretStore::with_service("dev.paperplane.Paperplane.tests");
        for line in ["token", "one token"] {
            let Err(CoreError::Secrets(message)) = store.take_over(line) else {
                panic!("took over {line:?}");
            };
            assert!(!message.contains("token"), "{message}");
        }
    }

    /// Run by hand to check the real Keychain. It writes under a separate test service and
    /// deletes what it wrote: `cargo test -p paperplane-secrets -- --ignored`
    #[test]
    #[ignore = "writes to the real macOS Keychain"]
    fn manual_sign_ins_move_from_one_store_to_another() {
        let store = |name: &str| {
            KeychainSecretStore::with_service(&format!("dev.paperplane.Paperplane.tests.{name}"))
        };
        let (old, new) = (store("old"), store("new"));
        let accounts = [AccountId::new(1), AccountId::new(2)];
        assert_eq!(old.hand_over(), "");
        for account in accounts {
            old.put(account, &Secret::new(format!("token {account:?}")))
                .unwrap();
        }
        // Taking over twice replaces what is there.
        for _ in 0..2 {
            new.take_over(&old.hand_over()).unwrap();
        }
        let same = accounts.map(|a| new.get(a).unwrap() == old.get(a).unwrap());
        for account in accounts {
            old.delete(account).unwrap();
            new.delete(account).unwrap();
        }
        assert_eq!(same, [true, true]);
    }
}
