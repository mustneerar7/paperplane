//! Who signed in: Google's userinfo, checked against the Gmail mailbox Paperplane will read.

use oauth2::AccessToken;
use paperplane_core::{AuthError, CoreError, CoreResult};
use reqwest::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::api::GmailProfile;
use crate::auth::GoogleAuth;

pub(crate) const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
pub(crate) const GMAIL_PROFILE_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/profile";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    email: String,
    display_name: Option<String>,
    picture: Option<String>,
    history_id: String,
}

impl Profile {
    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    pub fn picture(&self) -> Option<&str> {
        self.picture.as_deref()
    }

    #[allow(dead_code, reason = "stored once M2 adds sync state")]
    pub fn history_id(&self) -> &str {
        &self.history_id
    }
}

/// Who Google says signed in, with a verified address.
#[derive(Debug)]
pub(crate) struct Identity {
    pub(crate) email: String,
    display_name: Option<String>,
    picture: Option<String>,
}

#[derive(Deserialize)]
struct UserInfo {
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    name: Option<String>,
    picture: Option<String>,
}

/// Google's error bodies: `{"error": {"message": ...}}` from APIs, or
/// `{"error": "...", "error_description": ...}` from OAuth endpoints.
#[derive(Deserialize)]
pub(crate) struct ErrorBody {
    error: ErrorDetail,
    error_description: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ErrorDetail {
    Api {
        message: String,
        #[serde(default)]
        errors: Vec<ErrorReason>,
    },
    OAuth(String),
}

#[derive(Deserialize)]
struct ErrorReason {
    #[serde(default)]
    reason: String,
}

impl ErrorBody {
    /// Whether an API error gives `reason`, such as `rateLimitExceeded`.
    pub(crate) fn has_reason(&self, reason: &str) -> bool {
        match &self.error {
            ErrorDetail::Api { errors, .. } => errors.iter().any(|e| e.reason == reason),
            ErrorDetail::OAuth(_) => false,
        }
    }

    pub(crate) fn oauth_code(&self) -> Option<&str> {
        match &self.error {
            ErrorDetail::OAuth(code) => Some(code),
            ErrorDetail::Api { .. } => None,
        }
    }

    pub(crate) fn message(self) -> String {
        match self.error {
            ErrorDetail::Api { message, .. } => message,
            ErrorDetail::OAuth(code) => match self.error_description {
                Some(description) => format!("{code}: {description}"),
                None => code,
            },
        }
    }
}

impl GoogleAuth {
    pub(crate) async fn fetch_identity(&self, access_token: &AccessToken) -> CoreResult<Identity> {
        let info: UserInfo = self
            .get_json(&self.endpoints().userinfo, access_token, "userinfo")
            .await?;
        let Some(email) = info.email.filter(|email| !email.is_empty()) else {
            tracing::warn!("Google's userinfo had no email address");
            return Err(AuthError::UnsupportedAccount.into());
        };
        if !info.email_verified {
            tracing::warn!("Google says the account's email address is not verified");
            return Err(AuthError::UnsupportedAccount.into());
        }
        Ok(Identity {
            email,
            display_name: info.name.filter(|name| !name.is_empty()),
            picture: info.picture.filter(|url| !url.is_empty()),
        })
    }

    /// Checks that the mailbox `access_token` opens belongs to `identity`.
    pub(crate) async fn fetch_profile(
        &self,
        identity: Identity,
        access_token: &AccessToken,
    ) -> CoreResult<Profile> {
        let mailbox: GmailProfile = self
            .get_json(
                &self.endpoints().gmail_profile,
                access_token,
                "Gmail profile",
            )
            .await?;
        // A different address means a delegated or otherwise odd account.
        if !mailbox.email_address.eq_ignore_ascii_case(&identity.email) {
            tracing::warn!("the Gmail mailbox belongs to a different address than the sign-in");
            return Err(AuthError::UnsupportedAccount.into());
        }

        Ok(Profile {
            email: identity.email,
            display_name: identity.display_name,
            picture: identity.picture,
            history_id: mailbox.history_id,
        })
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        url: &str,
        access_token: &AccessToken,
        what: &str,
    ) -> CoreResult<T> {
        let response = self
            .http()
            .get(url)
            .bearer_auth(access_token.secret())
            .send()
            .await
            .map_err(|e| {
                tracing::warn!(error = %e, "could not reach Google for the {what}");
                CoreError::Network(format!("could not reach Google for the {what}: {e}"))
            })?;

        let status = response.status();
        if !status.is_success() {
            let message = response
                .json::<ErrorBody>()
                .await
                .ok()
                .map(ErrorBody::message);
            tracing::warn!(%status, message, "Google refused the {what} request");
            return Err(match status {
                // A rejected token, or an API the project has not enabled.
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => AuthError::Rejected.into(),
                _ => {
                    CoreError::Network(format!("Google answered the {what} request with {status}"))
                }
            });
        }

        response.json().await.map_err(|e| {
            tracing::error!(error = %e, "could not read Google's {what} reply");
            CoreError::Network(format!("Google's {what} reply could not be read"))
        })
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::test_util::{self, GMAIL_PROFILE_RESPONSE, USERINFO_RESPONSE};

    async fn fetch(userinfo: (u16, &str), gmail: (u16, &str)) -> (CoreResult<Profile>, MockServer) {
        let server = MockServer::start().await;
        test_util::mount_profile(&server, userinfo, gmail).await;
        (fetch_from(&server).await, server)
    }

    async fn fetch_from(server: &MockServer) -> CoreResult<Profile> {
        let auth = test_util::auth_for(server);
        let token = AccessToken::new("ya29.access".to_owned());
        let identity = auth.fetch_identity(&token).await?;
        auth.fetch_profile(identity, &token).await
    }

    async fn gmail_calls(server: &MockServer) -> usize {
        let requests = server.received_requests().await.unwrap();
        requests
            .iter()
            .filter(|r| r.url.path().starts_with("/gmail/"))
            .count()
    }

    #[tokio::test]
    async fn a_verified_matching_account_gives_its_profile() {
        let (result, _) = fetch((200, USERINFO_RESPONSE), (200, GMAIL_PROFILE_RESPONSE)).await;
        let profile = result.unwrap();
        assert_eq!(profile.email(), "ada@example.com");
        assert_eq!(profile.display_name(), Some("Ada Lovelace"));
        assert_eq!(profile.history_id(), "123456");
        assert_eq!(profile.picture(), None);
    }

    #[tokio::test]
    async fn the_picture_url_is_kept() {
        let userinfo = r#"{"email":"ada@example.com","email_verified":true,"picture":"https://lh3.example/a=s96-c"}"#;
        let (result, _) = fetch((200, userinfo), (200, GMAIL_PROFILE_RESPONSE)).await;
        assert_eq!(
            result.unwrap().picture(),
            Some("https://lh3.example/a=s96-c")
        );
    }

    #[tokio::test]
    async fn both_calls_send_the_access_token() {
        let server = MockServer::start().await;
        for (route, body) in [
            ("/userinfo", USERINFO_RESPONSE),
            ("/gmail/v1/users/me/profile", GMAIL_PROFILE_RESPONSE),
        ] {
            Mock::given(method("GET"))
                .and(path(route))
                .and(header("authorization", "Bearer ya29.access"))
                .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
                .expect(1)
                .mount(&server)
                .await;
        }
        fetch_from(&server).await.unwrap();
    }

    #[tokio::test]
    async fn an_unverified_email_is_refused_before_gmail_is_asked() {
        let userinfo = r#"{"email":"ada@example.com","email_verified":false}"#;
        let (result, server) = fetch((200, userinfo), (200, GMAIL_PROFILE_RESPONSE)).await;
        assert_eq!(result, Err(CoreError::Auth(AuthError::UnsupportedAccount)));
        assert_eq!(gmail_calls(&server).await, 0);
    }

    #[tokio::test]
    async fn no_email_is_refused() {
        let (result, _) = fetch((200, r#"{"sub":"1"}"#), (200, GMAIL_PROFILE_RESPONSE)).await;
        assert_eq!(result, Err(CoreError::Auth(AuthError::UnsupportedAccount)));
    }

    #[tokio::test]
    async fn a_mailbox_of_another_address_is_refused() {
        let gmail = r#"{"emailAddress":"boss@example.com","historyId":"1"}"#;
        let (result, _) = fetch((200, USERINFO_RESPONSE), (200, gmail)).await;
        assert_eq!(result, Err(CoreError::Auth(AuthError::UnsupportedAccount)));
    }

    #[tokio::test]
    async fn addresses_match_regardless_of_case() {
        let gmail = r#"{"emailAddress":"Ada@Example.com","historyId":"1"}"#;
        let (result, _) = fetch((200, USERINFO_RESPONSE), (200, gmail)).await;
        assert_eq!(result.unwrap().email(), "ada@example.com");
    }

    #[tokio::test]
    async fn a_missing_or_empty_name_is_none() {
        let userinfo = r#"{"email":"ada@example.com","email_verified":true,"name":""}"#;
        let (result, _) = fetch((200, userinfo), (200, GMAIL_PROFILE_RESPONSE)).await;
        assert_eq!(result.unwrap().display_name(), None);
    }

    #[tokio::test]
    async fn a_rejected_token_is_rejected() {
        let body = r#"{"error":"invalid_token","error_description":"Invalid Credentials"}"#;
        let (result, _) = fetch((401, body), (200, GMAIL_PROFILE_RESPONSE)).await;
        assert_eq!(result, Err(CoreError::Auth(AuthError::Rejected)));
    }

    #[tokio::test]
    async fn a_disabled_gmail_api_is_rejected() {
        let body = r#"{"error":{"code":403,"message":"Gmail API has not been used in project 1 before or it is disabled.","status":"PERMISSION_DENIED"}}"#;
        let (result, _) = fetch((200, USERINFO_RESPONSE), (403, body)).await;
        assert_eq!(result, Err(CoreError::Auth(AuthError::Rejected)));
    }

    #[tokio::test]
    async fn a_server_error_is_a_network_error() {
        let (result, _) = fetch((500, "oops"), (200, GMAIL_PROFILE_RESPONSE)).await;
        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
    }

    #[tokio::test]
    async fn an_unreadable_reply_is_a_network_error() {
        let (result, _) = fetch((200, USERINFO_RESPONSE), (200, "not json")).await;
        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
    }

    #[test]
    fn error_bodies_of_both_shapes_give_a_message() {
        let api: ErrorBody = serde_json::from_str(r#"{"error":{"message":"disabled"}}"#).unwrap();
        assert_eq!(api.message(), "disabled");
        let oauth: ErrorBody =
            serde_json::from_str(r#"{"error":"invalid_token","error_description":"Bad"}"#).unwrap();
        assert_eq!(oauth.message(), "invalid_token: Bad");
    }
}
