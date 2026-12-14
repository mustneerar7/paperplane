//! Paperplane core: domain types, ports and services for the mail client.
//!
//! Layer rule: core depends on no other workspace crate and on neither GPUI nor Diesel,
//! so the UI and storage layers plug in through the ports defined here.
#![cfg_attr(test, allow(clippy::unwrap_used))]

use std::fmt;
use std::sync::{Arc, Mutex};

mod error;
mod events;
mod model;
mod ports;
mod provider;
mod runtime;
mod services;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use error::{AuthError, CoreError, CoreResult};
pub use events::{CoreEvent, EventBus, EventReceiver, EventRecvError};
pub use model::{
    Account, AccountId, AccountStatus, NewAccount, ProviderKind, Secret, SettingKey, Timestamp,
};
pub use ports::{AccountRepository, SecretStore, SettingsRepository};
pub use provider::{AuthProvider, MailProvider};
pub use runtime::{CoreRuntime, CoreTask};
pub use services::CounterService;

/// The single cloneable handle to core that the UI and app hold.
#[derive(Clone)]
pub struct Core {
    inner: Arc<Inner>,
}

/// Everything a [`Core`] shares between its clones.
pub(crate) struct Inner {
    pub(crate) runtime: CoreRuntime,
    pub(crate) bus: EventBus,
    pub(crate) settings: Arc<dyn SettingsRepository>,
    /// Serialises counter changes across concurrent calls.
    pub(crate) counter_lock: Arc<Mutex<()>>,
}

impl Core {
    /// The counter service.
    pub fn counter(&self) -> CounterService<'_> {
        CounterService::new(&self.inner)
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
    settings: Option<Arc<dyn SettingsRepository>>,
}

impl CoreBuilder {
    /// Starts a builder around the runtime core will own.
    pub fn new(runtime: CoreRuntime) -> Self {
        Self {
            runtime,
            settings: None,
        }
    }

    /// Sets the settings port.
    pub fn settings(mut self, settings: Arc<dyn SettingsRepository>) -> Self {
        self.settings = Some(settings);
        self
    }

    /// Builds the [`Core`], failing if a required port was not set.
    pub fn build(self) -> Result<Core, CoreBuildError> {
        let settings = self
            .settings
            .ok_or(CoreBuildError::MissingPort("settings"))?;
        Ok(Core {
            inner: Arc::new(Inner {
                runtime: self.runtime,
                bus: EventBus::new(),
                settings,
                counter_lock: Arc::new(Mutex::new(())),
            }),
        })
    }
}

impl fmt::Debug for CoreBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreBuilder")
            .field("settings", &self.settings.is_some())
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
    use crate::test_support::InMemorySettings;

    #[test]
    fn build_without_settings_port_fails() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap()).build();
        assert_eq!(result.err(), Some(CoreBuildError::MissingPort("settings")));
    }

    #[test]
    fn build_with_settings_port_succeeds() {
        let result = CoreBuilder::new(CoreRuntime::new().unwrap())
            .settings(Arc::new(InMemorySettings::new()))
            .build();
        assert!(result.is_ok());
    }
}
