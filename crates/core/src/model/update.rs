use super::Timestamp;
use crate::error::CoreError;

/// A release that is newer than the running app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    /// The page that says what is new, where the release can also be downloaded by hand.
    pub notes_url: String,
    /// What is new, in Markdown.
    pub notes: Option<String>,
    /// The size of the download, in bytes.
    pub size: u64,
}

/// What the updater can do with a release where this app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSupport {
    Installs,
    /// It can only say that there is one, and the user installs it by hand.
    AnnouncesOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// This build has no updater.
    Off,
    Idle {
        /// When the last check that worked was, if there was one since the start.
        checked_at: Option<Timestamp>,
    },
    Checking,
    /// Waits for the user to download it, here or in the browser.
    Available(UpdateInfo),
    Downloading {
        update: UpdateInfo,
        percent: u8,
    },
    /// Gets installed when the app restarts or quits.
    Ready(UpdateInfo),
    Failed(CoreError),
}
