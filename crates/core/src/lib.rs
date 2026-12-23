//! Paperplane core: domain types, ports and services for the mail client.
//!
//! Layer rule: core depends on no other workspace crate and on neither GPUI nor Diesel,
//! so the UI and storage layers plug in through the ports defined here.
#![cfg_attr(test, allow(clippy::unwrap_used))]

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod attach;
mod error;
mod events;
mod mime;
mod model;
mod ports;
mod provider;
mod received;
mod runtime;
mod services;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use error::{AuthError, CoreError, CoreResult};
pub use events::{CoreEvent, EventBus, EventReceiver, EventRecvError};
pub use model::{
    Account, AccountId, AccountStatus, Address, Answer, Appearance, Attachment, Avatar, Block,
    BlockKind, BlockRole, CarriedFiles, Contact, ContactUse, Draft, DraftAttachment,
    DraftAttachmentId, DraftId, Label, LabelColor, LabelId, LabelKind, ListCounter,
    MAX_ATTACHMENTS_SIZE, MAX_LIST_DEPTH, MailChanges, Marks, MessageAttachment, MessageBatch,
    MessageBody, MessageHeader, MessageId, MessageKind, NewAccount, NewLabel, NewMessage,
    ProviderKind, ReplyContext, ReplyHeaders, ReplyKind, RichDoc, Run, RunStyle, SavedDraft,
    Secret, SendCheck, SettingKey, Signature, SignatureId, SyncState, SystemLabel, Thread,
    ThreadAction, ThreadCursor, ThreadId, ThreadSummary, Timestamp, UpdateInfo, UpdateState,
    UpdateSupport, is_link_target,
};
pub use ports::{
    AccountRepository, ComposeRepository, DownloadProgress, MailRepository, SecretStore,
    SettingsRepository, StagedUpdate, SyncStateRepository, Updater,
};
pub use provider::{
    AccessGrant, AccessTokens, AuthProvider, LoginOutcome, LoginSession, MailProvider,
    MessageFilter, ProviderFuture,
};
pub use received::name_on_disk;
pub use runtime::{CoreRuntime, CoreTask};
pub use services::{
    AccountService, ComposeService, CounterService, LoginHandle, MailService, PreferencesService,
    SignOutOutcome, SyncService, UpdateService,
};

use crate::received::OpenedFiles;
use crate::services::{Scheduler, TokenCache, Updates};

/// The single cloneable handle to core that the UI and app hold.
#[derive(Clone)]
pub struct Core {
    inner: Arc<Inner>,
}

/// Everything a [`Core`] shares between its clones.
pub(crate) struct Inner {
    pub(crate) version: String,
    pub(crate) release_notes: String,
    pub(crate) runtime: CoreRuntime,
    pub(crate) bus: EventBus,
    pub(crate) settings: Arc<dyn SettingsRepository>,
    pub(crate) accounts: Arc<dyn AccountRepository>,
    pub(crate) mail: Arc<dyn MailRepository>,
    pub(crate) compose: Arc<dyn ComposeRepository>,
    pub(crate) sync_state: Arc<dyn SyncStateRepository>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) providers: Arc<HashMap<ProviderKind, Arc<dyn AuthProvider>>>,
    pub(crate) mail_providers: HashMap<ProviderKind, Arc<dyn MailProvider>>,
    pub(crate) tokens: Arc<TokenCache>,
    pub(crate) scheduler: Arc<Scheduler>,
    pub(crate) updates: Arc<Updates>,
    pub(crate) counter_lock: Arc<Mutex<()>>,
    pub(crate) login_lock: Arc<Mutex<()>>,
    pub(crate) attach_lock: Arc<Mutex<()>>,
    pub(crate) opened_files: Option<OpenedFiles>,
}

impl Core {
    /// The counter service.
    pub fn counter(&self) -> CounterService<'_> {
        CounterService::new(&self.inner)
    }

    /// The preferences service.
    pub fn preferences(&self) -> PreferencesService<'_> {
        PreferencesService::new(&self.inner)
    }

    /// The account service.
    pub fn accounts(&self) -> AccountService<'_> {
        AccountService::new(&self.inner)
    }

    pub fn mail(&self) -> MailService<'_> {
        MailService::new(&self.inner)
    }

    pub fn compose(&self) -> ComposeService<'_> {
        ComposeService::new(&self.inner)
    }

    pub fn sync(&self) -> SyncService<'_> {
        SyncService::new(&self.inner)
    }

    pub fn updates(&self) -> UpdateService<'_> {
        UpdateService::new(&self.inner)
    }

    /// The version of the app, as `CoreBuilder::version` set it.
    pub fn version(&self) -> &str {
        &self.inner.version
    }

    /// What is new in this version, in Markdown. Only a release has notes.
    pub fn release_notes(&self) -> Option<&str> {
        let notes = self.inner.release_notes.trim();
        (!notes.is_empty()).then_some(notes)
    }

    /// A new subscription to core events.
    pub fn events(&self) -> EventReceiver {
        self.inner.bus.subscribe()
    }
}

impl fmt::Debug for Core {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Core").finish_non_exhaustive()
    }
}

impl fmt::Debug for Inner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inner").finish_non_exhaustive()
    }
}

/// Assembles a [`Core`] from a runtime and the ports `app` provides.
#[must_use]
pub struct CoreBuilder {
    runtime: CoreRuntime,
    version: String,
    release_notes: String,
    settings: Option<Arc<dyn SettingsRepository>>,
    accounts: Option<Arc<dyn AccountRepository>>,
    mail: Option<Arc<dyn MailRepository>>,
    compose: Option<Arc<dyn ComposeRepository>>,
    sync_state: Option<Arc<dyn SyncStateRepository>>,
    secrets: Option<Arc<dyn SecretStore>>,
    providers: HashMap<ProviderKind, Arc<dyn AuthProvider>>,
    mail_providers: HashMap<ProviderKind, Arc<dyn MailProvider>>,
    opened_files: Option<OpenedFiles>,
    updater: Option<Arc<dyn Updater>>,
}

impl CoreBuilder {
    /// Starts a builder around the runtime core will own.
    pub fn new(runtime: CoreRuntime) -> Self {
        Self {
            runtime,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            release_notes: String::new(),
            settings: None,
            accounts: None,
            mail: None,
            compose: None,
            sync_state: None,
            secrets: None,
            providers: HashMap::new(),
            mail_providers: HashMap::new(),
            opened_files: None,
            updater: None,
        }
    }

    /// Sets the version of the app. Without it, core gives Cargo's.
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    /// Sets what is new in this version, in Markdown. Optional.
    pub fn release_notes(mut self, notes: impl Into<String>) -> Self {
        self.release_notes = notes.into();
        self
    }

    /// Sets the settings port.
    pub fn settings(mut self, settings: Arc<dyn SettingsRepository>) -> Self {
        self.settings = Some(settings);
        self
    }
    pub fn accounts(mut self, accounts: Arc<dyn AccountRepository>) -> Self {
        self.accounts = Some(accounts);
        self
    }
    pub fn mail(mut self, mail: Arc<dyn MailRepository>) -> Self {
        self.mail = Some(mail);
        self
    }
    pub fn compose(mut self, compose: Arc<dyn ComposeRepository>) -> Self {
        self.compose = Some(compose);
        self
    }
    pub fn sync_state(mut self, sync_state: Arc<dyn SyncStateRepository>) -> Self {
        self.sync_state = Some(sync_state);
        self
    }
    pub fn secrets(mut self, secrets: Arc<dyn SecretStore>) -> Self {
        self.secrets = Some(secrets);
        self
    }

    /// Adds a sign-in provider under its own kind, replacing any earlier one of that kind.
    /// Providers are optional: one that is missing makes its logins fail as not configured.
    pub fn auth_provider(mut self, provider: Arc<dyn AuthProvider>) -> Self {
        self.providers.insert(provider.kind(), provider);
        self
    }

    pub fn mail_provider(mut self, provider: Arc<dyn MailProvider>) -> Self {
        self.mail_providers.insert(provider.kind(), provider);
        self
    }

    /// Sets where to put received files for other apps to open. Building the core deletes
    /// everything in this folder. Optional: without it, received files can only be saved.
    pub fn opened_files(mut self, folder: PathBuf) -> Self {
        self.opened_files = Some(OpenedFiles::new(folder));
        self
    }

    /// Sets what finds new releases. Optional: without it, the app never looks for one.
    pub fn updater(mut self, updater: Arc<dyn Updater>) -> Self {
        self.updater = Some(updater);
        self
    }

    /// Builds the [`Core`], failing if a required port was not set.
    pub fn build(self) -> Result<Core, CoreBuildError> {
        let settings = self
            .settings
            .ok_or(CoreBuildError::MissingPort("settings"))?;
        let accounts = self
            .accounts
            .ok_or(CoreBuildError::MissingPort("accounts"))?;
        let mail = self.mail.ok_or(CoreBuildError::MissingPort("mail"))?;
        let compose = self.compose.ok_or(CoreBuildError::MissingPort("compose"))?;
        let sync_state = self
            .sync_state
            .ok_or(CoreBuildError::MissingPort("sync_state"))?;
        let secrets = self.secrets.ok_or(CoreBuildError::MissingPort("secrets"))?;
        if let Some(opened) = &self.opened_files {
            opened.clear();
        }
        let bus = EventBus::new();
        let updates = Updates::new(self.updater, settings.clone(), bus.clone());
        Ok(Core {
            inner: Arc::new(Inner {
                version: self.version,
                release_notes: self.release_notes,
                runtime: self.runtime,
                bus,
                settings,
                accounts,
                mail,
                compose,
                sync_state,
                secrets,
                providers: Arc::new(self.providers),
                mail_providers: self.mail_providers,
                tokens: Arc::new(TokenCache::default()),
                scheduler: Arc::new(Scheduler::new()),
                updates: Arc::new(updates),
                counter_lock: Arc::new(Mutex::new(())),
                login_lock: Arc::new(Mutex::new(())),
                attach_lock: Arc::new(Mutex::new(())),
                opened_files: self.opened_files,
            }),
        })
    }
}

impl fmt::Debug for CoreBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreBuilder")
            .field("version", &self.version)
            .field("settings", &self.settings.is_some())
            .field("accounts", &self.accounts.is_some())
            .field("mail", &self.mail.is_some())
            .field("compose", &self.compose.is_some())
            .field("sync_state", &self.sync_state.is_some())
            .field("secrets", &self.secrets.is_some())
            .field("providers", &self.providers.keys().collect::<Vec<_>>())
            .field(
                "mail_providers",
                &self.mail_providers.keys().collect::<Vec<_>>(),
            )
            .field("opened_files", &self.opened_files)
            .field("updater", &self.updater.is_some())
            .finish_non_exhaustive()
    }
}

/// Why [`CoreBuilder::build`] failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CoreBuildError {
    /// A required port was never set on the builder.
    #[error("core cannot start: the {0} port was not provided")]
    MissingPort(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        InMemoryAccounts, InMemoryCompose, InMemoryMail, InMemorySecretStore, InMemorySettings,
        InMemorySyncState,
    };

    #[test]
    fn build_without_settings_port_fails() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap()).build();
        assert_eq!(result.err(), Some(CoreBuildError::MissingPort("settings")));
    }

    #[test]
    fn build_without_accounts_port_fails() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .build();
        assert_eq!(result.err(), Some(CoreBuildError::MissingPort("accounts")));
    }

    #[test]
    fn build_without_mail_port_fails() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(Arc::new(InMemoryAccounts::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .build();
        assert_eq!(result.err(), Some(CoreBuildError::MissingPort("mail")));
    }

    #[test]
    fn build_without_compose_port_fails() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(Arc::new(InMemoryAccounts::new()))
            .mail(Arc::new(InMemoryMail::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .build();
        assert_eq!(result.err(), Some(CoreBuildError::MissingPort("compose")));
    }

    #[test]
    fn build_without_sync_state_port_fails() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(Arc::new(InMemoryAccounts::new()))
            .mail(Arc::new(InMemoryMail::new()))
            .compose(Arc::new(InMemoryCompose::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .build();
        assert_eq!(
            result.err(),
            Some(CoreBuildError::MissingPort("sync_state"))
        );
    }

    #[test]
    fn build_without_secrets_port_fails() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(Arc::new(InMemoryAccounts::new()))
            .mail(Arc::new(InMemoryMail::new()))
            .compose(Arc::new(InMemoryCompose::new()))
            .sync_state(Arc::new(InMemorySyncState::new()))
            .build();
        assert_eq!(result.err(), Some(CoreBuildError::MissingPort("secrets")));
    }

    #[test]
    fn build_with_every_port_succeeds_without_providers() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(Arc::new(InMemoryAccounts::new()))
            .mail(Arc::new(InMemoryMail::new()))
            .compose(Arc::new(InMemoryCompose::new()))
            .sync_state(Arc::new(InMemorySyncState::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .build();
        assert!(result.is_ok());
    }
    #[test]
    fn building_deletes_the_files_opened_last_time() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("opened");
        std::fs::create_dir_all(folder.join("1/m1/0")).unwrap();
        let old = folder.join("1/m1/0/a.pdf");
        std::fs::write(&old, "old").unwrap();
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .accounts(Arc::new(InMemoryAccounts::new()))
            .mail(Arc::new(InMemoryMail::new()))
            .compose(Arc::new(InMemoryCompose::new()))
            .sync_state(Arc::new(InMemorySyncState::new()))
            .secrets(Arc::new(InMemorySecretStore::new()))
            .opened_files(folder.clone())
            .build();
        assert!(result.is_ok());
        assert!(!folder.exists() && dir.path().exists());
    }
}
