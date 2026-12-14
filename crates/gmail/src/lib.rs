//! Paperplane's Gmail provider: Google sign-in now, the Gmail API in M2.
//!
//! Layer rule: only this crate knows about oauth2 or Google's endpoints. It implements core's
//! provider traits, and `app` registers it with core.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod auth;
mod config;
mod loopback;
mod profile;

pub use auth::GoogleAuth;
pub use config::{ConfigError, GoogleClientConfig};
