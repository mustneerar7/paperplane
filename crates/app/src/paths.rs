//! Where Paperplane keeps its data, config, logs and cache.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use directories::ProjectDirs;

// Moves every folder under one root, for tests and throwaway runs.
const HOME_VAR: &str = "PAPERPLANE_HOME";

// Also the future bundle identifier (`dev.paperplane.Paperplane`): changing it would strand
// every existing install's data in the old folder.
const QUALIFIER: &str = "dev";
const ORGANIZATION: &str = "paperplane";
const APPLICATION: &str = "Paperplane";

const DB_FILE: &str = "paperplane.db";
const LOG_FILE: &str = "paperplane.log";
const OPENED_FILES: &str = "attachments";
const UPDATES: &str = "updates";

#[derive(Debug, Clone)]
pub struct AppPaths {
    data_dir: PathBuf,
    config_dir: PathBuf,
    logs_dir: PathBuf,
    cache_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Result<Self> {
        Self::resolve_from(std::env::var_os(HOME_VAR))
    }

    // Takes the variable's value as an argument because tests can't set env vars:
    // `set_var` is unsafe in edition 2024, and the workspace denies unsafe code.
    fn resolve_from(home: Option<OsString>) -> Result<Self> {
        match home.filter(|home| !home.is_empty()) {
            Some(home) => Ok(Self::under(Path::new(&home))),
            None => Self::platform(),
        }
    }

    fn under(root: &Path) -> Self {
        Self {
            data_dir: root.join("data"),
            config_dir: root.join("config"),
            logs_dir: root.join("logs"),
            cache_dir: root.join("cache"),
        }
    }

    fn platform() -> Result<Self> {
        let dirs = ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)
            .context("could not find the home folder to keep Paperplane's data in")?;
        // Windows copies the folder for roaming data to a server, which a mailbox is too big for.
        let data_dir = dirs.data_local_dir().to_path_buf();
        Ok(Self {
            logs_dir: data_dir.join("logs"),
            config_dir: dirs.config_local_dir().to_path_buf(),
            cache_dir: dirs.cache_dir().to_path_buf(),
            data_dir,
        })
    }

    pub fn create(&self) -> Result<()> {
        for dir in [&self.data_dir, &self.config_dir, &self.logs_dir] {
            fs::create_dir_all(dir)
                .with_context(|| format!("could not create {}", dir.display()))?;
        }
        Ok(())
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn log_file(&self) -> PathBuf {
        self.logs_dir.join(LOG_FILE)
    }

    /// Copies of received files for other apps to open. Emptied at each start.
    pub fn opened_files(&self) -> PathBuf {
        self.cache_dir.join(OPENED_FILES)
    }

    /// Downloaded updates. Emptied at each start.
    pub fn updates(&self) -> PathBuf {
        self.cache_dir.join(UPDATES)
    }

    pub fn db_file(&self) -> PathBuf {
        self.data_dir.join(DB_FILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paperplane_home_puts_every_folder_under_it() {
        let paths = AppPaths::resolve_from(Some("/tmp/pp".into())).unwrap();
        assert_eq!(paths.data_dir(), Path::new("/tmp/pp/data"));
        assert_eq!(paths.config_dir(), Path::new("/tmp/pp/config"));
        assert_eq!(paths.log_file(), Path::new("/tmp/pp/logs/paperplane.log"));
        assert_eq!(paths.db_file(), Path::new("/tmp/pp/data/paperplane.db"));
        assert_eq!(paths.opened_files(), Path::new("/tmp/pp/cache/attachments"));
        assert_eq!(paths.updates(), Path::new("/tmp/pp/cache/updates"));
    }

    // `PAPERPLANE_HOME= cargo run` should behave like not setting it, not write to the cwd.
    #[test]
    fn an_empty_paperplane_home_falls_back_to_the_platform_folders() {
        let paths = AppPaths::resolve_from(Some("".into())).unwrap();
        assert!(paths.data_dir().is_absolute());
        assert_eq!(paths.data_dir(), AppPaths::platform().unwrap().data_dir());
    }

    #[test]
    fn logs_live_under_the_platform_data_folder() {
        let paths = AppPaths::resolve_from(None).unwrap();
        assert_eq!(
            paths.log_file(),
            paths.data_dir().join("logs/paperplane.log")
        );
    }

    // Drafts keep their files in an `attachments` folder too, and this one is emptied.
    #[test]
    fn opened_files_are_apart_from_the_data() {
        let paths = AppPaths::resolve_from(None).unwrap();
        assert!(!paths.opened_files().starts_with(paths.data_dir()));
        assert!(!paths.data_dir().starts_with(paths.opened_files()));
    }

    #[test]
    fn create_makes_every_folder_and_can_run_twice() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::under(&root.path().join("nested"));
        paths.create().unwrap();
        paths.create().unwrap();
        for dir in [&paths.data_dir, &paths.config_dir, &paths.logs_dir] {
            assert!(dir.is_dir(), "{} was not created", dir.display());
        }
    }
}
