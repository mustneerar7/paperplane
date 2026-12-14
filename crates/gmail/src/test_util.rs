//! A fake Google for the crate's tests, so no test talks to the real one.

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::auth::GoogleAuth;
use crate::config::GoogleClientConfig;

pub(crate) const CLIENT_ID: &str = "1234-abc.apps.googleusercontent.com";
pub(crate) const CLIENT_SECRET: &str = "GOCSPX-s3cret";

/// What Google's token endpoint sends for a sign-in that granted every scope.
pub(crate) const GOOD_TOKEN_RESPONSE: &str = r#"{
    "access_token": "ya29.access",
    "expires_in": 3599,
    "refresh_token": "1//refresh",
    "scope": "openid https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/userinfo.profile https://www.googleapis.com/auth/gmail.readonly",
    "token_type": "Bearer",
    "id_token": "header.payload.signature"
}"#;

pub(crate) fn config() -> GoogleClientConfig {
    GoogleClientConfig::new(CLIENT_ID, CLIENT_SECRET)
}

/// A token endpoint at `/token` that answers every request with `status` and `body`.
pub(crate) async fn token_server(status: u16, body: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(status).set_body_raw(body, "application/json"))
        .mount(&server)
        .await;
    server
}

/// A [`GoogleAuth`] whose token calls go to `server`.
pub(crate) fn auth_for(server: &MockServer) -> GoogleAuth {
    GoogleAuth::with_token_url(
        config(),
        reqwest::Client::new(),
        &format!("{}/token", server.uri()),
    )
}
