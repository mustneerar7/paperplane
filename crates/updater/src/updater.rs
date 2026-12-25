use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use paperplane_core::{
    CoreError, CoreResult, DownloadProgress, ProviderFuture, StagedUpdate, UpdateInfo,
    UpdateSupport, Updater,
};

use crate::config::UpdateConfig;
use crate::download::download;
use crate::feed::{Release, ReleaseFeed};
use crate::install::{Installer, SignIns, for_this_app};

/// Core's [`Updater`], on the releases of this repository.
pub struct ReleaseUpdater {
    feed: ReleaseFeed,
    folder: PathBuf,
    installer: Arc<dyn Installer>,
    /// What the last check found. Core knows only what it shows of a release.
    found: Arc<Mutex<Option<Release>>>,
}

impl ReleaseUpdater {
    /// `version` is the one of the running app. Everything in `folder` is deleted: downloads
    /// go there, and one left from the last run was not installed.
    pub fn new(
        config: UpdateConfig,
        version: &str,
        folder: PathBuf,
        sign_ins: SignIns,
    ) -> CoreResult<Self> {
        let feed = ReleaseFeed::new(config, version)?;
        let installer = for_this_app(&folder, sign_ins);
        Ok(Self::with(feed, folder, installer))
    }

    fn with(feed: ReleaseFeed, folder: PathBuf, installer: Arc<dyn Installer>) -> Self {
        match std::fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(%error, "could not empty the updates folder");
            }
            _ => {}
        }
        Self {
            feed,
            folder,
            installer,
            found: Arc::default(),
        }
    }
}

impl Updater for ReleaseUpdater {
    fn support(&self) -> UpdateSupport {
        self.installer.support()
    }

    fn check(&self) -> ProviderFuture<Option<UpdateInfo>> {
        let (feed, found) = (self.feed.clone(), self.found.clone());
        Box::pin(async move {
            let release = feed.latest().await?;
            let info = release.as_ref().map(|release| release.info.clone());
            *found.lock().unwrap_or_else(PoisonError::into_inner) = release;
            Ok(info)
        })
    }

    fn stage(
        &self,
        update: &UpdateInfo,
        progress: DownloadProgress,
    ) -> ProviderFuture<Arc<dyn StagedUpdate>> {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let release = found.clone().filter(|release| release.info == *update);
        let (http, folder) = (self.feed.http.clone(), self.folder.clone());
        let installer = self.installer.clone();
        Box::pin(async move {
            let release = release.ok_or(CoreError::NotFound("update"))?;
            let download = download(&http, &release, &folder, &progress).await?;
            let stage = move || {
                let staged = installer.stage(download.path(), &release.info)?;
                download.keep();
                Ok(staged)
            };
            tokio::task::spawn_blocking(stage)
                .await
                .unwrap_or(Err(CoreError::Cancelled))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::download::sha256;
    use crate::test_util::{FEED_PATH, FakeReleases, TARGET, feed};

    const APP: &[u8] = b"a whole new Paperplane";

    /// Stages an update by reading it, or refuses it.
    #[derive(Default)]
    struct FakeInstaller {
        refuses: bool,
        staged: Mutex<Vec<Vec<u8>>>,
    }

    struct Staged;

    impl StagedUpdate for Staged {
        fn restart_path(&self) -> Option<PathBuf> {
            None
        }

        fn install(&self, _restart: bool) -> CoreResult<()> {
            Ok(())
        }
    }

    impl Installer for FakeInstaller {
        fn support(&self) -> UpdateSupport {
            UpdateSupport::Installs
        }

        fn stage(&self, file: &Path, _update: &UpdateInfo) -> CoreResult<Arc<dyn StagedUpdate>> {
            if self.refuses {
                return Err(CoreError::UpdateRejected("test".to_owned()));
            }
            self.staged
                .lock()
                .unwrap()
                .push(std::fs::read(file).unwrap());
            Ok(Arc::new(Staged))
        }
    }

    struct Setup {
        releases: FakeReleases,
        installer: Arc<FakeInstaller>,
        updater: ReleaseUpdater,
        dir: TempDir,
    }

    impl Setup {
        async fn new(refuses: bool) -> Self {
            let releases = FakeReleases::new().await;
            let dir = tempfile::tempdir().unwrap();
            let installer = Arc::new(FakeInstaller {
                refuses,
                ..FakeInstaller::default()
            });
            let updater = ReleaseUpdater::with(
                releases.feed("0.1.87"),
                dir.path().join("updates"),
                installer.clone(),
            );
            Self {
                releases,
                installer,
                updater,
                dir,
            }
        }

        /// Publishes a release whose feed says `promised`, and gets it.
        async fn stage(&self, url: &str, promised: &[u8]) -> CoreResult<Vec<u64>> {
            let mut feed = feed("0.1.90", url, promised);
            feed["platforms"][TARGET]["sha256"] = sha256(promised).into();
            self.releases.publish(&feed).await;
            let update = self.updater.check().await?.unwrap();
            let seen = Arc::new(Mutex::new(vec![]));
            let progress = {
                let seen = seen.clone();
                Arc::new(move |done| seen.lock().unwrap().push(done))
            };
            self.updater.stage(&update, progress).await?;
            let seen = seen.lock().unwrap().clone();
            Ok(seen)
        }

        async fn stage_served(&self, served: &[u8], promised: &[u8]) -> CoreResult<Vec<u64>> {
            self.releases.serve_file("/app", served).await;
            let url = format!("{}/app", self.releases.server.uri());
            self.stage(&url, promised).await
        }

        fn files(&self) -> usize {
            std::fs::read_dir(self.dir.path().join("updates"))
                .map(Iterator::count)
                .unwrap_or(0)
        }
    }

    fn is_rejected<T>(result: &CoreResult<T>) -> bool {
        matches!(result, Err(CoreError::UpdateRejected(_)))
    }

    #[tokio::test]
    async fn the_installer_gets_exactly_the_published_file() {
        let s = Setup::new(false).await;
        let seen = s.stage_served(APP, APP).await.unwrap();
        assert_eq!(seen.last(), Some(&(APP.len() as u64)));
        assert_eq!(*s.installer.staged.lock().unwrap(), [APP]);
        assert_eq!(s.files(), 1);
    }

    #[tokio::test]
    async fn a_file_other_than_the_signed_one_is_deleted() {
        let other = b"a whole new paperplane";
        let longer = [APP, b"!"].concat();
        for served in [&other[..], &APP[1..], &longer] {
            let s = Setup::new(false).await;
            assert!(is_rejected(&s.stage_served(served, APP).await));
            assert!(s.installer.staged.lock().unwrap().is_empty());
            assert_eq!(s.files(), 0);
        }
    }

    #[tokio::test]
    async fn a_file_that_the_installer_refuses_is_deleted() {
        let s = Setup::new(true).await;
        assert!(is_rejected(&s.stage_served(APP, APP).await));
        assert_eq!(s.files(), 0);
    }

    #[tokio::test]
    async fn a_download_that_breaks_off_starts_again() {
        let s = Setup::new(false).await;
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/app", server.local_addr().unwrap());
        let serve = tokio::spawn(async move {
            for sent in [&APP[..5], APP] {
                let (mut stream, _) = server.accept().await.unwrap();
                let _ = stream.read(&mut [0; 1024]).await.unwrap();
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", APP.len());
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(sent).await.unwrap();
            }
        });
        s.stage(&url, APP).await.unwrap();
        serve.await.unwrap();
        assert_eq!(*s.installer.staged.lock().unwrap(), [APP]);
    }

    #[tokio::test]
    async fn only_the_release_that_was_found_can_be_downloaded() {
        let s = Setup::new(false).await;
        let update = UpdateInfo {
            version: "0.1.90".to_owned(),
            notes_url: String::new(),
            notes: None,
            size: 1,
        };
        let result = s.updater.stage(&update, Arc::new(|_| {})).await;
        assert_eq!(result.err(), Some(CoreError::NotFound("update")));
    }

    #[tokio::test]
    async fn starting_the_app_empties_the_folder() {
        let releases = FakeReleases::new().await;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("updates");
        std::fs::create_dir_all(folder.join("old")).unwrap();
        std::fs::write(folder.join("old/app"), "old").unwrap();
        let config = releases.config();
        let sign_ins: SignIns = Arc::new(String::new);
        let updater = ReleaseUpdater::new(config, "0.1.87", folder.clone(), sign_ins).unwrap();
        assert!(!folder.exists() && dir.path().exists());
        assert_eq!(updater.support(), UpdateSupport::AnnouncesOnly);
    }

    #[tokio::test]
    #[ignore = "the Release workflow runs it on the files of a release"]
    async fn manual_signed_release_passes_every_check() {
        let var = |name| std::env::var(name).unwrap();
        let folder = PathBuf::from(var("PAPERPLANE_RELEASE_FOLDER"));
        let read = |name: &str| std::fs::read(folder.join(name)).unwrap();

        let releases = FakeReleases::new().await;
        let signature = String::from_utf8(read("latest.json.minisig")).unwrap();
        releases.serve(&read("latest.json"), Some(&signature)).await;
        let server = releases.server.uri();
        let keys = var("PAPERPLANE_RELEASE_KEYS");
        let config = UpdateConfig::new(&format!("{server}{FEED_PATH}"), &keys).unwrap();
        for target in [TARGET, "windows-x86_64"] {
            let mut feed = ReleaseFeed::over_http(config.clone(), "0.0.0");
            target.clone_into(&mut feed.system.target);
            let mut release = feed.latest().await.unwrap().unwrap();

            // The real address has no file before the release is published.
            let file = release.url.path_segments().unwrap().next_back().unwrap();
            let route = format!("/{file}");
            releases.serve_file(&route, &read(file)).await;
            release.url = format!("{server}{route}").parse().unwrap();
            let dir = tempfile::tempdir().unwrap();
            let progress: DownloadProgress = Arc::new(|_| {});
            let file = download(&feed.http, &release, dir.path(), &progress).await;
            let file = file.unwrap();
            // The Release workflow runs the Windows installer itself.
            #[cfg(target_os = "macos")]
            if target == TARGET {
                crate::install::macos::tests::updates_to(file.path(), &release.info);
            }
            assert!(file.path().exists());
        }
    }
}
