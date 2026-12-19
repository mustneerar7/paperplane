//! A fake Google for the crate's tests, so no test talks to the real one.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use paperplane_core::{AccessTokens, AccountId, ProviderFuture, Secret};
use reqwest::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::api::GmailApi;
use crate::auth::{Endpoints, GoogleAuth};
use crate::config::GoogleClientConfig;

pub(crate) const CLIENT_ID: &str = "1234-abc.apps.googleusercontent.com";
pub(crate) const CLIENT_SECRET: &str = "GOCSPX-s3cret";

/// What Google's token endpoint sends for a sign-in that granted every scope.
pub(crate) const GOOD_TOKEN_RESPONSE: &str = r#"{
    "access_token": "ya29.access",
    "expires_in": 3599,
    "refresh_token": "1//refresh",
    "scope": "openid https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/userinfo.profile https://www.googleapis.com/auth/gmail.modify",
    "token_type": "Bearer",
    "id_token": "header.payload.signature"
}"#;

/// Google's userinfo for a verified account.
pub(crate) const USERINFO_RESPONSE: &str = r#"{
    "sub": "1234567890",
    "email": "ada@example.com",
    "email_verified": true,
    "name": "Ada Lovelace"
}"#;

/// The smallest valid PNG: one transparent pixel.
pub(crate) const AVATAR_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

/// Gmail's profile for the same mailbox.
pub(crate) const GMAIL_PROFILE_RESPONSE: &str = r#"{
    "emailAddress": "ada@example.com",
    "messagesTotal": 42,
    "threadsTotal": 30,
    "historyId": "123456"
}"#;

pub(crate) fn config() -> GoogleClientConfig {
    GoogleClientConfig::new(CLIENT_ID, CLIENT_SECRET)
}

/// Mounts a JSON answer for `method` requests to `route` on `server`.
pub(crate) async fn mount(
    server: &MockServer,
    http_method: &str,
    route: &str,
    status: u16,
    body: &str,
) {
    Mock::given(method(http_method))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_raw(body, "application/json"))
        .mount(server)
        .await;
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

/// Mounts userinfo and the Gmail profile on `server`, each as `(status, body)`.
pub(crate) async fn mount_profile(server: &MockServer, userinfo: (u16, &str), gmail: (u16, &str)) {
    for (route, (status, body)) in [
        ("/userinfo", userinfo),
        ("/gmail/v1/users/me/profile", gmail),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(status).set_body_raw(body, "application/json"))
            .mount(server)
            .await;
    }
}

/// A fake Google where a whole sign-in succeeds, profile picture included.
pub(crate) async fn google_server() -> MockServer {
    google_server_with(&[GOOD_TOKEN_RESPONSE]).await
}

/// As `google_server`, but it answers the token requests with `tokens`, one each.
pub(crate) async fn google_server_with(tokens: &[&str]) -> MockServer {
    let server = MockServer::start().await;
    for body in tokens {
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(*body, "application/json"))
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    let userinfo = USERINFO_RESPONSE.replace(
        r#""name": "Ada Lovelace""#,
        &format!(
            r#""name": "Ada Lovelace", "picture": "{}/avatar.png""#,
            server.uri()
        ),
    );
    mount_profile(&server, (200, &userinfo), (200, GMAIL_PROFILE_RESPONSE)).await;
    Mock::given(method("GET"))
        .and(path("/avatar.png"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(AVATAR_PNG, "image/png"))
        .mount(&server)
        .await;
    server
}

/// A [`GoogleAuth`] whose calls all go to `server`.
pub(crate) fn auth_for(server: &MockServer) -> GoogleAuth {
    GoogleAuth::with_endpoints(
        config(),
        reqwest::Client::new(),
        Endpoints::at(&server.uri()),
    )
}

/// Hands out `token-0`, then `token-1` after the first replacement, and so on.
#[derive(Default)]
pub(crate) struct FakeTokens {
    replaced: AtomicUsize,
}

impl AccessTokens for FakeTokens {
    fn get(&self, _: AccountId) -> ProviderFuture<Secret> {
        let token = Secret::new(format!("token-{}", self.replaced.load(Ordering::SeqCst)));
        Box::pin(async move { Ok(token) })
    }

    fn replace(&self, account: AccountId, _: Secret) -> ProviderFuture<Secret> {
        self.replaced.fetch_add(1, Ordering::SeqCst);
        self.get(account)
    }
}

/// A [`GmailApi`] for the mailbox under `/me` on `server`, with retries that do not wait.
pub(crate) fn api_for(server: &MockServer) -> GmailApi {
    let base = Url::parse(&format!("{}/me", server.uri())).unwrap();
    GmailApi::with_base(reqwest::Client::new(), base, Duration::from_millis(1))
}
