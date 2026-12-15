//! In-memory fakes of the ports, for tests in core and in other crates.
//!
//! Enabled by the `test-support` feature, and always on in core's own tests.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::channel::oneshot;

use crate::error::{CoreError, CoreResult};
use crate::model::{
    Account, AccountId, AccountStatus, Label, LabelId, MessageBatch, NewAccount, NewLabel,
    ProviderKind, Secret, SettingKey, Thread, ThreadCursor, ThreadId, ThreadSummary, Timestamp,
};
use crate::ports::{AccountRepository, MailRepository, SecretStore, SettingsRepository};
use crate::provider::{
    AccessGrant, AccessTokens, AuthProvider, LoginOutcome, LoginSession, MailProvider,
    ProviderFuture,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic in another test thread must not cascade, so ignore poisoning.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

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

/// An [`AccountRepository`] backed by a `Vec`, with the same upsert rule as the database:
/// signing the same provider and email in again updates that account.
#[derive(Debug, Default)]
pub struct InMemoryAccounts {
    state: Mutex<AccountsState>,
}

#[derive(Debug, Default)]
struct AccountsState {
    last_id: i64,
    accounts: Vec<Account>,
}

impl InMemoryAccounts {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, AccountsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AccountRepository for InMemoryAccounts {
    fn insert(&self, new: &NewAccount) -> CoreResult<Account> {
        let mut state = self.state();
        let existing = state
            .accounts
            .iter_mut()
            .find(|a| a.provider == new.provider && a.email == new.email);
        if let Some(account) = existing {
            account.display_name.clone_from(&new.display_name);
            account.avatar.clone_from(&new.avatar);
            account.scopes.clone_from(&new.scopes);
            account.status = new.status;
            return Ok(account.clone());
        }
        state.last_id += 1;
        let account = Account {
            id: AccountId::new(state.last_id),
            provider: new.provider,
            email: new.email.clone(),
            display_name: new.display_name.clone(),
            avatar: new.avatar.clone(),
            scopes: new.scopes.clone(),
            status: new.status,
            created_at: Timestamp::now(),
        };
        state.accounts.push(account.clone());
        Ok(account)
    }

    fn get(&self, id: AccountId) -> CoreResult<Option<Account>> {
        Ok(self.state().accounts.iter().find(|a| a.id == id).cloned())
    }

    fn list(&self) -> CoreResult<Vec<Account>> {
        Ok(self.state().accounts.clone())
    }

    fn update_status(&self, id: AccountId, status: AccountStatus) -> CoreResult<()> {
        let mut state = self.state();
        let account = state
            .accounts
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or(CoreError::NotFound("account"))?;
        account.status = status;
        Ok(())
    }

    fn delete(&self, id: AccountId) -> CoreResult<()> {
        self.state().accounts.retain(|a| a.id != id);
        Ok(())
    }
}

/// A [`MailRepository`] that keeps labels only; everything about messages fails.
#[derive(Debug, Default)]
pub struct InMemoryMail {
    state: Mutex<MailState>,
}

#[derive(Debug, Default)]
struct MailState {
    last_id: i64,
    labels: Vec<(AccountId, Label)>,
}

impl InMemoryMail {
    pub fn new() -> Self {
        Self::default()
    }

    fn no_messages<T>() -> CoreResult<T> {
        Err(CoreError::Storage(
            "InMemoryMail does not store messages".to_owned(),
        ))
    }
}

impl MailRepository for InMemoryMail {
    fn replace_labels(&self, account: AccountId, labels: &[NewLabel]) -> CoreResult<()> {
        let state = &mut *lock(&self.state);
        let (old, others): (Vec<_>, Vec<_>) =
            state.labels.drain(..).partition(|(a, _)| *a == account);
        state.labels = others;
        for new in labels {
            let known = old.iter().find(|(_, l)| l.remote_id == new.remote_id);
            let id = known.map_or_else(
                || {
                    state.last_id += 1;
                    LabelId::new(state.last_id)
                },
                |(_, l)| l.id,
            );
            let label = Label {
                id,
                remote_id: new.remote_id.clone(),
                name: new.name.clone(),
                kind: new.kind,
                unread_count: new.unread_count,
            };
            state.labels.push((account, label));
        }
        Ok(())
    }

    fn upsert_messages(&self, _: AccountId, _: &MessageBatch) -> CoreResult<()> {
        Self::no_messages()
    }

    fn set_message_labels(&self, _: AccountId, _: &str, _: &[String]) -> CoreResult<()> {
        Self::no_messages()
    }

    fn delete_messages(&self, _: AccountId, _: &[String]) -> CoreResult<()> {
        Self::no_messages()
    }

    fn list_labels(&self, account: AccountId) -> CoreResult<Vec<Label>> {
        let state = lock(&self.state);
        let mut labels: Vec<_> = state
            .labels
            .iter()
            .filter(|(a, _)| *a == account)
            .map(|(_, label)| label.clone())
            .collect();
        labels.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        Ok(labels)
    }

    fn list_threads(
        &self,
        _: AccountId,
        _: LabelId,
        _: u32,
        _: Option<ThreadCursor>,
    ) -> CoreResult<Vec<ThreadSummary>> {
        Self::no_messages()
    }

    fn get_thread(&self, _: ThreadId) -> CoreResult<Option<Thread>> {
        Self::no_messages()
    }
}

/// A Gmail [`MailProvider`] that answers with what the test queued. Like a real one, it gets
/// an access token before each call.
#[derive(Debug, Default)]
pub struct FakeMailProvider {
    labels: Mutex<VecDeque<CoreResult<Vec<NewLabel>>>>,
    tokens_used: Arc<Mutex<Vec<Secret>>>,
}

impl FakeMailProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn expect_labels(&self, result: CoreResult<Vec<NewLabel>>) {
        lock(&self.labels).push_back(result);
    }

    pub fn tokens_used(&self) -> Vec<Secret> {
        lock(&self.tokens_used).clone()
    }
}

impl MailProvider for FakeMailProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gmail
    }

    fn list_labels(
        &self,
        account: AccountId,
        tokens: Arc<dyn AccessTokens>,
    ) -> ProviderFuture<Vec<NewLabel>> {
        let result = lock(&self.labels).pop_front().unwrap_or_else(|| {
            Err(CoreError::Network(
                "FakeMailProvider: no label list was expected".to_owned(),
            ))
        });
        let used = self.tokens_used.clone();
        Box::pin(async move {
            let token = tokens.get(account).await?;
            lock(&used).push(token);
            result
        })
    }
}

/// A Gmail [`AuthProvider`] that the test scripts: each login, refresh and revoke answers
/// with what the test queued, and everything it was sent is recorded.
#[derive(Debug, Default)]
pub struct FakeAuthProvider {
    logins: Mutex<VecDeque<oneshot::Receiver<CoreResult<LoginOutcome>>>>,
    login_hints: Mutex<Vec<Option<String>>>,
    refreshes: Mutex<VecDeque<CoreResult<AccessGrant>>>,
    refreshed_with: Mutex<Vec<Secret>>,
    revokes: Mutex<VecDeque<CoreResult<()>>>,
    revoked: Mutex<Vec<Secret>>,
}

impl FakeAuthProvider {
    /// The URL every fake login hands out.
    pub const LOGIN_URL: &'static str = "https://login.example/consent";

    pub fn new() -> Self {
        Self::default()
    }

    /// Queues one login and returns the sender that finishes it. Dropping the sender fails
    /// the login as cancelled; `is_canceled` on it tells whether core gave up on the login.
    pub fn expect_login(&self) -> oneshot::Sender<CoreResult<LoginOutcome>> {
        let (tx, rx) = oneshot::channel();
        lock(&self.logins).push_back(rx);
        tx
    }

    /// The login hint of every login so far.
    pub fn login_hints(&self) -> Vec<Option<String>> {
        lock(&self.login_hints).clone()
    }

    /// Queues the answer to the next refresh.
    pub fn expect_refresh(&self, result: CoreResult<AccessGrant>) {
        lock(&self.refreshes).push_back(result);
    }

    /// The refresh token of every refresh so far.
    pub fn refreshed_with(&self) -> Vec<Secret> {
        lock(&self.refreshed_with).clone()
    }

    /// Queues the answer to the next revoke; revokes succeed when nothing is queued.
    pub fn expect_revoke(&self, result: CoreResult<()>) {
        lock(&self.revokes).push_back(result);
    }

    /// The refresh token of every revoke so far.
    pub fn revoked(&self) -> Vec<Secret> {
        lock(&self.revoked).clone()
    }
}

impl AuthProvider for FakeAuthProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gmail
    }

    fn begin_login(&self, login_hint: Option<String>) -> ProviderFuture<LoginSession> {
        lock(&self.login_hints).push(login_hint);
        let login = lock(&self.logins).pop_front();
        Box::pin(async move {
            let rx = login.ok_or_else(|| {
                CoreError::Network("FakeAuthProvider: no login was expected".to_owned())
            })?;
            Ok(LoginSession::new(Self::LOGIN_URL, async move {
                rx.await.unwrap_or(Err(CoreError::Cancelled))
            }))
        })
    }

    fn refresh_access_token(&self, refresh_token: Secret) -> ProviderFuture<AccessGrant> {
        lock(&self.refreshed_with).push(refresh_token);
        let result = lock(&self.refreshes).pop_front().unwrap_or_else(|| {
            Err(CoreError::Network(
                "FakeAuthProvider: no refresh was expected".to_owned(),
            ))
        });
        Box::pin(async move { result })
    }

    fn revoke(&self, refresh_token: Secret) -> ProviderFuture<()> {
        lock(&self.revoked).push(refresh_token);
        let result = lock(&self.revokes).pop_front().unwrap_or(Ok(()));
        Box::pin(async move { result })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_account(email: &str) -> NewAccount {
        NewAccount {
            provider: ProviderKind::Gmail,
            email: email.to_owned(),
            display_name: None,
            avatar: None,
            scopes: vec![],
            status: AccountStatus::Active,
        }
    }

    #[test]
    fn signing_the_same_account_in_again_updates_it() {
        let accounts = InMemoryAccounts::new();
        let first = accounts.insert(&new_account("ada@example.com")).unwrap();
        let other = accounts.insert(&new_account("bob@example.com")).unwrap();
        let mut again = new_account("ada@example.com");
        again.display_name = Some("Ada".to_owned());
        let updated = accounts.insert(&again).unwrap();

        assert_eq!(updated.id, first.id);
        assert_ne!(other.id, first.id);
        assert_eq!(updated.display_name.as_deref(), Some("Ada"));
        assert_eq!(accounts.list().unwrap().len(), 2);
    }

    #[test]
    fn status_changes_and_deletes() {
        let accounts = InMemoryAccounts::new();
        let id = accounts.insert(&new_account("ada@example.com")).unwrap().id;
        accounts
            .update_status(id, AccountStatus::NeedsReauth)
            .unwrap();
        assert_eq!(
            accounts.get(id).unwrap().unwrap().status,
            AccountStatus::NeedsReauth
        );
        accounts.delete(id).unwrap();
        assert_eq!(accounts.get(id).unwrap(), None);
        assert_eq!(
            accounts.update_status(id, AccountStatus::Active),
            Err(CoreError::NotFound("account"))
        );
    }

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
