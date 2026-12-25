#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(any(windows, test))]
mod windows;

use std::path::Path;
use std::sync::Arc;

use paperplane_core::{CoreError, CoreResult, StagedUpdate, UpdateInfo, UpdateSupport};

/// Gives the saved sign-ins, in the form that the new version reads after [`crate::TAKE_OVER`].
pub type SignIns = Arc<dyn Fn() -> String + Send + Sync>;

/// Puts a new version in place, in the way of one system.
pub(crate) trait Installer: Send + Sync {
    fn support(&self) -> UpdateSupport;

    /// Gets a download ready, so that installing it is quick. The file is the one that the
    /// feed was signed for. May block.
    fn stage(&self, file: &Path, update: &UpdateInfo) -> CoreResult<Arc<dyn StagedUpdate>>;
}

/// The installer for the running app. `folder` is where downloads go.
pub(crate) fn for_this_app(folder: &Path, sign_ins: SignIns) -> Arc<dyn Installer> {
    #[cfg(target_os = "macos")]
    if let Some(installer) = macos::MacInstaller::for_this_app(folder, sign_ins) {
        return Arc::new(installer);
    }
    #[cfg(windows)]
    if let Some(installer) = windows::WindowsInstaller::for_this_app() {
        return Arc::new(installer);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (folder, sign_ins);
    Arc::new(ByHand)
}

/// For an app that cannot replace itself: the user downloads the release by hand.
struct ByHand;

impl Installer for ByHand {
    fn support(&self) -> UpdateSupport {
        UpdateSupport::AnnouncesOnly
    }

    fn stage(&self, _file: &Path, _update: &UpdateInfo) -> CoreResult<Arc<dyn StagedUpdate>> {
        Err(CoreError::NotFound("installer"))
    }
}
