//! Repositories that implement core's ports.

mod accounts;
mod compose;
mod mail;
mod search;
mod settings;
mod sync_state;

pub(crate) use accounts::DieselAccounts;
pub(crate) use compose::{DieselCompose, recount_contacts};
pub(crate) use mail::DieselMail;
pub(crate) use settings::DieselSettings;
pub(crate) use sync_state::DieselSyncState;

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
