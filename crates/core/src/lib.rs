//! Paperplane core: domain types, ports and services for the mail client.
//!
//! Layer rule: core depends on no other workspace crate and on neither GPUI nor Diesel,
//! so the UI and storage layers plug in through the ports defined here.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod error;
mod events;
mod model;
mod ports;
mod runtime;
mod services;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use error::{AuthError, CoreError, CoreResult};
pub use events::{CoreEvent, EventBus, EventReceiver, EventRecvError};
pub use model::{SettingKey, Timestamp};
pub use ports::SettingsRepository;
pub use runtime::{CoreRuntime, CoreTask};
