//! Application services: the counter, accounts, preferences and mail sync.

mod accounts;
mod counter;
#[cfg(test)]
mod fixture;
mod mail;
mod preferences;
mod sync;
mod tokens;

pub use accounts::{AccountService, LoginHandle, SignOutOutcome};
pub use counter::CounterService;
pub use mail::MailService;
pub use preferences::PreferencesService;
pub use sync::SyncService;
pub(crate) use tokens::TokenCache;
