//! Paperplane's updater: finds a new release, checks that we made it, and downloads it.
//!
//! Every release has a feed, `latest.json`, that lists its files. One signature on the feed
//! covers the version and the hash of each file, so nothing else has to be trusted: not the
//! network, and not the server the files come from.
//!
//! Layer rule: this crate depends on core alone, and only `app` depends on it.
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod config;
mod download;
mod feed;
mod install;
#[cfg(test)]
mod test_util;
mod updater;

pub use config::{ConfigError, UpdateConfig};
pub use updater::ReleaseUpdater;

use paperplane_core::CoreError;

/// Logs why an update was turned down, and gives the error for it.
fn rejected(reason: impl Into<String>) -> CoreError {
    let reason = reason.into();
    tracing::error!(%reason, "rejected an update");
    CoreError::UpdateRejected(reason)
}
