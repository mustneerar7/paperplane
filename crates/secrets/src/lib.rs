//! Paperplane secrets: refresh tokens in the OS secret store, never in SQLite or logs.
//!
//! Layer rule: only this crate knows about `keyring`. It implements core's `SecretStore`
//! port, and `app` hands it to core.
#![cfg_attr(test, allow(clippy::unwrap_used))]

#[cfg(target_os = "macos")]
mod hand_over;
mod keychain;

pub use keychain::KeychainSecretStore;
