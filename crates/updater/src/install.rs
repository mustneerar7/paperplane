use std::path::Path;
use std::sync::Arc;

use paperplane_core::{CoreError, CoreResult, StagedUpdate, UpdateInfo, UpdateSupport};

/// Puts a new version in place, in the way of one system.
pub(crate) trait Installer: Send + Sync {
    fn support(&self) -> UpdateSupport;

    /// Gets a download ready, so that installing it is quick. The file is the one that the
    /// feed was signed for. May block.
    fn stage(&self, file: &Path, update: &UpdateInfo) -> CoreResult<Arc<dyn StagedUpdate>>;
}

/// For a system without an installer yet: the user downloads the release by hand.
pub(crate) struct ByHand;

impl Installer for ByHand {
    fn support(&self) -> UpdateSupport {
        UpdateSupport::AnnouncesOnly
    }

    fn stage(&self, _file: &Path, _update: &UpdateInfo) -> CoreResult<Arc<dyn StagedUpdate>> {
        Err(CoreError::NotFound("installer"))
    }
}
