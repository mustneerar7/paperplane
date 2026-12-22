//! The feed: how it is fetched, checked and read.

use std::collections::HashMap;
use std::process::Command;
use std::time::Duration;

use minisign_verify::Signature;
use paperplane_core::{CoreError, CoreResult, UpdateInfo};
use reqwest::{Client, StatusCode, Url, redirect};
use semver::Version;
use serde::Deserialize;

use crate::config::UpdateConfig;
use crate::rejected;

const SCHEMA: u32 = 1;

const MAX_SIZE: usize = 64 * 1024;

const TIMEOUT: Duration = Duration::from_secs(30);

/// How long a download may stand still. How long it may take depends on the connection.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// GitHub redirects a download to the server that has the file.
const MAX_REDIRECTS: usize = 5;

/// Fields that this version does not know are ignored, so that a later one can add some.
#[derive(Debug, Deserialize)]
struct Feed {
    schema: u32,
    version: Version,
    notes_url: String,
    /// In Markdown. Releases up to 0.1.100 have none.
    notes: Option<String>,
    platforms: HashMap<String, FeedFile>,
}

#[derive(Debug, Deserialize)]
struct FeedFile {
    url: String,
    size: u64,
    sha256: String,
    /// The oldest system the release starts on.
    min_os: Option<String>,
}

/// A newer release, with its file for this system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    pub(crate) info: UpdateInfo,
    pub(crate) url: Url,
    /// In hexadecimal.
    pub(crate) sha256: String,
}

/// What a file has to be made for to run here.
#[derive(Debug, Clone)]
pub(crate) struct System {
    /// Such as `macos-aarch64`.
    pub(crate) target: String,
    pub(crate) os_version: fn() -> Option<String>,
}

impl System {
    fn current() -> Self {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        Self {
            target: format!("{os}-{arch}"),
            os_version: if cfg!(target_os = "macos") {
                macos_version
            } else {
                || None
            },
        }
    }
}

fn macos_version() -> Option<String> {
    let output = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    String::from_utf8(output.stdout).ok()
}

#[derive(Debug, Clone)]
pub(crate) struct ReleaseFeed {
    config: UpdateConfig,
    version: Version,
    pub(crate) system: System,
    pub(crate) http: Client,
}

impl ReleaseFeed {
    /// `version` is the one of the running app.
    pub(crate) fn new(config: UpdateConfig, version: &str) -> CoreResult<Self> {
        Self::build(config, version, true)
    }

    /// The fake server of the tests has no certificate.
    #[cfg(test)]
    pub(crate) fn over_http(config: UpdateConfig, version: &str) -> Self {
        Self::build(config, version, false).unwrap()
    }

    fn build(config: UpdateConfig, version: &str, https_only: bool) -> CoreResult<Self> {
        let http = Client::builder()
            .https_only(https_only)
            .redirect(redirect::Policy::limited(MAX_REDIRECTS))
            .user_agent(format!("Paperplane/{version}"))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(READ_TIMEOUT)
            .build()
            .map_err(|e| network("could not create the HTTP client", &e))?;
        let version = Version::parse(version)
            .map_err(|e| CoreError::Network(format!("the app has no usable version: {e}")))?;
        Ok(Self {
            config,
            version,
            system: System::current(),
            http,
        })
    }

    /// The newest release, or `None` when there is nothing newer for this system.
    pub(crate) async fn latest(&self) -> CoreResult<Option<Release>> {
        match self.fetch().await {
            // A release that came out between the two downloads makes them differ.
            Err(CoreError::UpdateRejected(_)) => self.fetch().await,
            answer => answer,
        }
    }

    async fn fetch(&self) -> CoreResult<Option<Release>> {
        let feed = self.config.feed.clone();
        let mut signature = feed.clone();
        signature.set_path(&format!("{}.minisig", feed.path()));

        let Some(feed) = self.get(feed).await? else {
            tracing::info!("no release has a feed yet");
            return Ok(None);
        };
        let Some(signature) = self.get(signature).await? else {
            return Err(rejected("the feed has no signature"));
        };
        self.verify(&feed, &signature)?;
        self.choose(&feed)
    }

    /// The file's content, or `None` if there is no such file.
    async fn get(&self, url: Url) -> CoreResult<Option<Vec<u8>>> {
        let unreachable = |e: reqwest::Error| network("could not reach the feed", &e);
        let request = self.http.get(url).timeout(TIMEOUT);
        let mut response = request.send().await.map_err(unreachable)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            let status = response.status();
            return Err(CoreError::Network(format!("the feed answered {status}")));
        }
        let mut content = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
            if content.len() + chunk.len() > MAX_SIZE {
                return Err(rejected("the feed is too large"));
            }
            content.extend_from_slice(&chunk);
        }
        Ok(Some(content))
    }

    fn verify(&self, feed: &[u8], signature: &[u8]) -> CoreResult<()> {
        let signature = std::str::from_utf8(signature)
            .ok()
            .and_then(|text| Signature::decode(text).ok())
            .ok_or_else(|| rejected("the feed's signature cannot be read"))?;
        let mut keys = self.config.keys.iter();
        if keys.any(|key| key.verify(feed, &signature, false).is_ok()) {
            Ok(())
        } else {
            Err(rejected("the feed is not signed with one of our keys"))
        }
    }

    // Only for a feed that passed `verify`.
    fn choose(&self, feed: &[u8]) -> CoreResult<Option<Release>> {
        let mut feed: Feed = serde_json::from_slice(feed)
            .map_err(|e| rejected(format!("the feed cannot be read: {e}")))?;
        if feed.schema != SCHEMA {
            let schema = feed.schema;
            return Err(rejected(format!(
                "the feed has the unknown schema {schema}"
            )));
        }
        if feed.version <= self.version {
            return Ok(None);
        }
        let (version, target) = (feed.version.to_string(), &self.system.target);
        let Some(file) = feed.platforms.remove(target) else {
            tracing::info!(%version, %target, "the new release has no file for this system");
            return Ok(None);
        };
        if let Some(needed) = &file.min_os {
            let running = (self.system.os_version)();
            if running.is_some_and(|running| is_older(&running, needed)) {
                tracing::info!(%version, %needed, "the new release needs a newer system");
                return Ok(None);
            }
        }
        let url = Url::parse(&file.url).map_err(|_| rejected("the feed has a broken address"))?;
        Ok(Some(Release {
            info: UpdateInfo {
                version,
                notes_url: feed.notes_url,
                notes: feed.notes,
                size: file.size,
            },
            url,
            sha256: file.sha256,
        }))
    }
}

/// Compares versions such as `11` and `15.2.1`, which `semver` does not take.
fn is_older(version: &str, than: &str) -> bool {
    let parts = |version: &str| {
        let mut parts = [0_u32; 3];
        for (part, text) in parts.iter_mut().zip(version.trim().split('.')) {
            *part = text.parse().unwrap_or(0);
        }
        parts
    };
    parts(version) < parts(than)
}

pub(crate) fn network(what: &str, error: &reqwest::Error) -> CoreError {
    let detail = format!("{what}: {error}");
    tracing::warn!(error = ?error, "{what}");
    CoreError::Network(detail)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::path;
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::test_util::{FEED_PATH, FakeReleases, TARGET, feed};

    async fn latest(releases: &FakeReleases, version: &str) -> CoreResult<Option<Release>> {
        releases.feed(version).latest().await
    }

    fn is_rejected(result: &CoreResult<Option<Release>>) -> bool {
        matches!(result, Err(CoreError::UpdateRejected(_)))
    }

    #[tokio::test]
    async fn a_newer_release_is_found_with_its_file() {
        let releases = FakeReleases::new().await;
        let feed = feed("0.1.100", "https://example.com/app", b"app");
        releases.publish(&feed).await;
        let release = latest(&releases, "0.1.99").await.unwrap().unwrap();
        assert_eq!(release.info.version, "0.1.100");
        assert_eq!(release.info.notes_url, "https://example.com/notes");
        assert_eq!(release.info.size, 3);
        assert_eq!(release.url.as_str(), "https://example.com/app");
        assert_eq!(release.info.notes, None);
    }

    #[tokio::test]
    async fn a_release_brings_its_notes() {
        let releases = FakeReleases::new().await;
        let mut feed = feed("0.1.100", "https://example.com/app", b"app");
        feed["notes"] = json!("- **New:** a paper plane\n");
        releases.publish(&feed).await;
        let release = latest(&releases, "0.1.99").await.unwrap().unwrap();
        assert_eq!(
            release.info.notes.as_deref(),
            Some("- **New:** a paper plane\n")
        );
    }

    #[tokio::test]
    async fn the_same_and_an_older_release_are_no_update() {
        let releases = FakeReleases::new().await;
        let feed = feed("0.1.90", "https://example.com/app", b"app");
        releases.publish(&feed).await;
        for running in ["0.1.90", "0.1.91", "0.2.0"] {
            assert_eq!(latest(&releases, running).await, Ok(None), "{running}");
        }
    }

    #[tokio::test]
    async fn without_a_feed_there_is_no_update() {
        let releases = FakeReleases::new().await;
        assert_eq!(latest(&releases, "0.1.87").await, Ok(None));
    }

    #[tokio::test]
    async fn the_spare_key_signs_as_well() {
        let releases = FakeReleases::new().await;
        let content = feed("0.1.90", "https://example.com/app", b"app").to_string();
        let signature = releases.spare.sign(content.as_bytes());
        releases.serve(content.as_bytes(), Some(&signature)).await;
        assert!(latest(&releases, "0.1.87").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn a_feed_that_we_did_not_sign_is_rejected() {
        let content = feed("0.1.90", "https://example.com/app", b"app").to_string();
        let forged = content.replace("0.1.90", "0.1.91");
        let stranger = crate::test_util::Signer::new();

        let releases = FakeReleases::new().await;
        let good = releases.key.sign(content.as_bytes());
        for (what, feed, signature) in [
            ("changed", &forged, Some(good)),
            (
                "another key",
                &content,
                Some(stranger.sign(content.as_bytes())),
            ),
            ("garbage", &content, Some("signed, honestly".to_owned())),
            ("missing", &content, None),
        ] {
            releases.server.reset().await;
            releases.serve(feed.as_bytes(), signature.as_deref()).await;
            assert!(is_rejected(&latest(&releases, "0.1.87").await), "{what}");
        }
    }

    // The example from minisign's documentation, of the content "test".
    #[test]
    fn a_legacy_signature_is_rejected() {
        let key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let config = UpdateConfig::new("https://example.com/latest.json", key).unwrap();
        let feed = ReleaseFeed::new(config.clone(), "0.1.87").unwrap();
        let signature = "untrusted comment: signature from minisign secret key
RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=
trusted comment: timestamp:1555779966\tfile:test
QtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==";
        let decoded = Signature::decode(signature).unwrap();
        assert!(config.keys[0].verify(b"test", &decoded, true).is_ok());
        assert!(feed.verify(b"test", signature.as_bytes()).is_err());
    }

    #[tokio::test]
    async fn a_release_between_the_two_downloads_is_fetched_again() {
        let releases = FakeReleases::new().await;
        let content = feed("0.1.90", "https://example.com/app", b"app").to_string();
        Mock::given(path(FEED_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&releases.server)
            .await;
        let signature = releases.key.sign(content.as_bytes());
        releases.serve(content.as_bytes(), Some(&signature)).await;
        assert!(latest(&releases, "0.1.87").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn a_feed_for_later_versions_of_the_app_is_rejected_or_understood() {
        let releases = FakeReleases::new().await;
        let mut later = feed("0.1.90", "https://example.com/app", b"app");
        later["codename"] = json!("Dart");
        releases.publish(&later).await;
        assert!(latest(&releases, "0.1.87").await.unwrap().is_some());

        releases.server.reset().await;
        later["schema"] = json!(2);
        releases.publish(&later).await;
        assert!(is_rejected(&latest(&releases, "0.1.87").await));
    }

    #[tokio::test]
    async fn a_huge_feed_is_rejected() {
        let releases = FakeReleases::new().await;
        let content = vec![b' '; MAX_SIZE + 1];
        let signature = releases.key.sign(&content);
        releases.serve(&content, Some(&signature)).await;
        assert!(is_rejected(&latest(&releases, "0.1.87").await));
    }

    #[tokio::test]
    async fn a_release_that_cannot_run_here_is_no_update() {
        let releases = FakeReleases::new().await;
        let mut release = feed("0.1.90", "https://example.com/app", b"app");
        release["platforms"][TARGET]["min_os"] = json!("15.0");
        releases.publish(&release).await;
        let mut feed = releases.feed("0.1.87");
        for (running, runs) in [
            (Some("14.7.1"), false),
            (Some("15.0"), true),
            (Some("26.1"), true),
            (None, true),
        ] {
            feed.system.os_version = match running {
                Some("14.7.1") => || Some("14.7.1\n".to_owned()),
                Some("15.0") => || Some("15.0\n".to_owned()),
                Some(_) => || Some("26.1\n".to_owned()),
                None => || None,
            };
            let found = feed.latest().await.unwrap().is_some();
            assert_eq!(found, runs, "{running:?}");
        }
        feed.system.target = "plan9-mips".to_owned();
        assert_eq!(feed.latest().await, Ok(None));
    }

    #[tokio::test]
    async fn a_server_error_is_not_a_rejection() {
        let releases = FakeReleases::new().await;
        Mock::given(path(FEED_PATH))
            .respond_with(ResponseTemplate::new(503))
            .mount(&releases.server)
            .await;
        let result = latest(&releases, "0.1.87").await;
        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
    }

    #[tokio::test]
    async fn a_release_build_refuses_plain_http() {
        let releases = FakeReleases::new().await;
        let feed = feed("0.1.90", "https://example.com/app", b"app");
        releases.publish(&feed).await;
        let strict = ReleaseFeed::new(releases.config(), "0.1.87").unwrap();
        assert!(matches!(strict.latest().await, Err(CoreError::Network(_))));
        assert!(
            releases
                .server
                .received_requests()
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn system_versions_compare_by_number() {
        assert!(is_older("9.10", "11.0"));
        assert!(is_older("15.2", "15.10"));
        assert!(!is_older("11", "11.0"));
        assert!(!is_older("15.2.1", "15.2"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_mac_knows_its_version() {
        let version = macos_version().unwrap();
        assert!(!is_older(&version, "11.0"), "{version}");
    }
}
