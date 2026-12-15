//! Paperplane's Gmail provider: Google sign-in and the Gmail API.
//!
//! Layer rule: only this crate knows about oauth2 or Google's endpoints. It implements core's
//! provider traits, and `app` registers it with core.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod api;
mod auth;
mod avatar;
mod body;
mod config;
mod loopback;
mod mail;
mod profile;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod test_util;
mod token;

pub use api::{
    GmailApi, GmailLabel, GmailMessage, GmailProfile, History, HistoryRecord, LabelChange, Mailbox,
    MessageChange, MessageRef, RawMessage,
};
pub use auth::{GoogleAuth, PendingLogin};
pub use config::{ConfigError, GoogleClientConfig};
pub use token::TokenSet;
