//! Runs a release's installer, `packaging/windows/installer.nsi`, without its window.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use paperplane_core::{CoreError, CoreResult, StagedUpdate, UpdateInfo, UpdateSupport};

use super::Installer;

pub(super) struct WindowsInstaller;

impl WindowsInstaller {
    /// `None` when the app runs from a folder that the installer did not make.
    pub(super) fn for_this_app() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let programs = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs");
        is_installed(&program, &programs).then_some(Self)
    }
}

fn is_installed(program: &Path, programs: &Path) -> bool {
    let Some(folder) = program.parent() else {
        return false;
    };
    // Windows does not care about the case of a path, and may give either.
    let same = |a: &Path, b: &Path| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    same(folder, &programs.join("Paperplane")) && folder.join("Uninstall.exe").exists()
}

impl Installer for WindowsInstaller {
    fn support(&self) -> UpdateSupport {
        UpdateSupport::Installs
    }

    fn stage(&self, file: &Path, update: &UpdateInfo) -> CoreResult<Arc<dyn StagedUpdate>> {
        let installer = file.with_file_name(format!("Paperplane-{}-setup.exe", update.version));
        std::fs::rename(file, &installer).map_err(failed)?;
        Ok(Arc::new(Staged { installer }))
    }
}

fn failed(error: std::io::Error) -> CoreError {
    CoreError::FileNotSaved(error.to_string())
}

struct Staged {
    installer: PathBuf,
}

/// `/S` hides the window, and `/UPDATE` gives this process time to end.
fn arguments(restart: bool) -> &'static [&'static str] {
    if restart {
        &["/S", "/UPDATE", "/RELAUNCH"]
    } else {
        &["/S", "/UPDATE"]
    }
}

impl StagedUpdate for Staged {
    /// The installer opens the new version.
    fn restart_path(&self) -> Option<PathBuf> {
        None
    }

    fn install(&self, restart: bool) -> CoreResult<()> {
        // The installer outlives this process, as Windows does not end a child with its parent.
        let installer = Command::new(&self.installer)
            .args(arguments(restart))
            .spawn();
        installer.map(|_| ()).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_restart_opens_the_new_version() {
        assert_eq!(arguments(true), ["/S", "/UPDATE", "/RELAUNCH"]);
        assert_eq!(arguments(false), ["/S", "/UPDATE"]);
    }

    #[test]
    fn the_download_becomes_a_program() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("0.1.90.download");
        std::fs::write(&file, "setup").unwrap();
        let update = UpdateInfo {
            version: "0.1.90".to_owned(),
            notes_url: String::new(),
            notes: None,
            size: 5,
        };
        let staged = WindowsInstaller.stage(&file, &update).unwrap();
        assert_eq!(staged.restart_path(), None);
        assert!(dir.path().join("Paperplane-0.1.90-setup.exe").exists() && !file.exists());
    }

    #[test]
    fn only_an_installed_app_updates_itself() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Paperplane");
        std::fs::create_dir(&folder).unwrap();
        let program = folder.join("Paperplane.exe");
        assert!(!is_installed(&program, dir.path()));
        std::fs::write(folder.join("Uninstall.exe"), "").unwrap();
        assert!(is_installed(&program, dir.path()));
        assert!(!is_installed(&program, &dir.path().join("other")));
    }
}
