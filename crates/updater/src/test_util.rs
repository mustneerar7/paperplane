//! A fake GitHub Releases, with throwaway keys to sign its feed.

use minisign::{KeyAlgorithm, KeyPair};
use serde_json::{Value, json};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::config::UpdateConfig;
use crate::feed::ReleaseFeed;

pub(crate) const FEED_PATH: &str = "/latest.json";

pub(crate) const TARGET: &str = "macos-aarch64";

pub(crate) struct Signer(KeyPair);

impl Signer {
    pub(crate) fn new() -> Self {
        Self(KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap())
    }

    pub(crate) fn sign(&self, content: &[u8]) -> String {
        let signature = minisign::sign(Some(&self.0.pk), &self.0.sk, content, None, None);
        signature.unwrap().into_string()
    }
}

pub(crate) struct FakeReleases {
    pub(crate) server: MockServer,
    pub(crate) key: Signer,
    pub(crate) spare: Signer,
}

impl FakeReleases {
    pub(crate) async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            key: Signer::new(),
            spare: Signer::new(),
        }
    }

    pub(crate) fn config(&self) -> UpdateConfig {
        let feed = format!("{}{FEED_PATH}", self.server.uri());
        let keys = [&self.key, &self.spare].map(|signer| signer.0.pk.to_base64());
        UpdateConfig::new(&feed, &keys.join(",")).unwrap()
    }

    /// The feed as the app of this version sees it, on an Apple silicon Mac.
    pub(crate) fn feed(&self, version: &str) -> ReleaseFeed {
        let mut feed = ReleaseFeed::over_http(self.config(), version);
        TARGET.clone_into(&mut feed.system.target);
        feed
    }

    pub(crate) async fn publish(&self, feed: &Value) {
        let feed = feed.to_string();
        let signature = self.key.sign(feed.as_bytes());
        self.serve(feed.as_bytes(), Some(&signature)).await;
    }

    pub(crate) async fn serve(&self, feed: &[u8], signature: Option<&str>) {
        self.serve_file(FEED_PATH, feed).await;
        if let Some(signature) = signature {
            let route = format!("{FEED_PATH}.minisig");
            self.serve_file(&route, signature.as_bytes()).await;
        }
    }

    pub(crate) async fn serve_file(&self, route: &str, content: &[u8]) {
        Mock::given(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(content))
            .mount(&self.server)
            .await;
    }
}

/// The feed of a release whose file for `TARGET` is at `url`.
pub(crate) fn feed(version: &str, url: &str, file: &[u8]) -> Value {
    json!({
        "schema": 1,
        "version": version,
        "notes_url": "https://example.com/notes",
        "platforms": {
            TARGET: { "url": url, "size": file.len(), "sha256": "" }
        }
    })
}
