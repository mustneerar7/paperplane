//! Application services: the counter, accounts, preferences, mail sync and updates.

mod accounts;
mod compose;
mod counter;
#[cfg(test)]
mod fixture;
mod mail;
mod preferences;
mod scheduler;
mod sync;
mod tokens;
mod updates;

pub use accounts::{AccountService, LoginHandle, SignOutOutcome};
pub use compose::ComposeService;
pub(crate) use compose::contact_uses;
pub use counter::CounterService;
pub use mail::MailService;
pub use preferences::PreferencesService;
pub(crate) use scheduler::Scheduler;
pub use sync::SyncService;
pub(crate) use tokens::TokenCache;
pub use updates::UpdateService;
pub(crate) use updates::Updates;
