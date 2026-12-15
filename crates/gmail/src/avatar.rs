//! The account's profile picture, downloaded once at sign-in so the UI never fetches it.

use std::time::Duration;

use paperplane_core::Avatar;
use reqwest::Url;
use reqwest::header::CONTENT_TYPE;

use crate::auth::GoogleAuth;

const MAX_BYTES: usize = 512 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

impl GoogleAuth {
    pub(crate) async fn fetch_avatar(&self, url: &str) -> Option<Avatar> {
        match self.download_avatar(url).await {
            Ok(avatar) => Some(avatar),
            Err(reason) => {
                tracing::warn!(%reason, "could not download the profile picture");
                None
            }
        }
    }

    async fn download_avatar(&self, url: &str) -> Result<Avatar, String> {
        let url = Url::parse(url).map_err(|_| "the picture URL is not a URL".to_owned())?;

        if url.scheme() != "https" && url.host_str() != Some("127.0.0.1") {
            return Err("the picture URL is not https".to_owned());
        }

        let mut response = self
            .http()
            .get(url)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("Google answered with {status}"));
        }
        let is_image = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("image/"));
        if !is_image {
            return Err("the reply is not an image".to_owned());
        }

        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| e.without_url().to_string())?
        {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BYTES {
                return Err(format!("the picture is over {MAX_BYTES} bytes"));
            }
        }
        if bytes.is_empty() {
            return Err("the picture is empty".to_owned());
        }
        Ok(Avatar::new(bytes))
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::test_util::{self, AVATAR_PNG};

    async fn serve(status: u16, content_type: &str, body: Vec<u8>) -> (MockServer, String) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/avatar.png"))
            .respond_with(ResponseTemplate::new(status).set_body_raw(body, content_type))
            .mount(&server)
            .await;
        let url = format!("{}/avatar.png", server.uri());
        (server, url)
    }

    #[tokio::test]
    async fn an_image_is_downloaded() {
        let (server, url) = serve(200, "image/png", AVATAR_PNG.to_vec()).await;
        let avatar = test_util::auth_for(&server).fetch_avatar(&url).await;
        assert_eq!(avatar.unwrap().bytes(), AVATAR_PNG);
    }

    #[tokio::test]
    async fn anything_else_gives_no_picture() {
        let too_big = vec![0; super::MAX_BYTES + 1];
        for (status, content_type, body) in [
            (404, "image/png", AVATAR_PNG.to_vec()),
            (200, "text/html", b"<html>".to_vec()),
            (200, "image/png", Vec::new()),
            (200, "image/png", too_big),
        ] {
            let (server, url) = serve(status, content_type, body).await;
            let avatar = test_util::auth_for(&server).fetch_avatar(&url).await;
            assert_eq!(avatar, None, "{status} {content_type}");
        }
    }

    #[tokio::test]
    async fn only_https_urls_are_fetched() {
        let (server, _) = serve(200, "image/png", AVATAR_PNG.to_vec()).await;
        let auth = test_util::auth_for(&server);
        assert_eq!(auth.fetch_avatar("http://example.com/a.png").await, None);
        assert_eq!(auth.fetch_avatar("not a url").await, None);
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}
