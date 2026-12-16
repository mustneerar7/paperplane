//! Google's token endpoints: swapping the authorization code for tokens, refreshing the
//! access token, and revoking the grant at sign-out.
//!
//! Token values never reach a log: error logs carry Google's error code and description,
//! or where a response failed to parse, but never a request or response body.

use std::borrow::Cow;
use std::error::Error;
use std::time::{Duration, Instant};

use oauth2::basic::{BasicErrorResponse, BasicErrorResponseType, BasicTokenResponse};
use oauth2::{
    AccessToken, AuthorizationCode, HttpClientError, PkceCodeVerifier, RedirectUrl, RefreshToken,
    RequestTokenError, TokenResponse,
};
use paperplane_core::{AccessGrant, AuthError, CoreError, CoreResult, Secret};
use reqwest::StatusCode;

use crate::auth::GoogleAuth;
use crate::profile::ErrorBody;

pub(crate) const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";

/// The one scope Paperplane cannot work without. Users can untick it on the consent screen.
/// What accounts signed in before Paperplane could change mail were asked for.
const GMAIL_READONLY: &str = "https://www.googleapis.com/auth/gmail.readonly";
/// Reading, changing and sending mail, but not deleting it for good.
pub(crate) const GMAIL_MODIFY: &str = "https://www.googleapis.com/auth/gmail.modify";

/// Taken off the token's lifetime, so it is refreshed before Google stops accepting it.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

type TokenError = RequestTokenError<HttpClientError<reqwest::Error>, BasicErrorResponse>;

/// The tokens one sign-in produced. The access token lives in memory only, and the refresh
/// token goes to the Keychain (step 06).
#[derive(Debug)]
pub struct TokenSet {
    access_token: AccessToken,
    refresh_token: RefreshToken,
    expires_at: Instant,
    scopes: Vec<String>,
}

impl TokenSet {
    pub fn access_token(&self) -> &AccessToken {
        &self.access_token
    }

    pub fn refresh_token(&self) -> &RefreshToken {
        &self.refresh_token
    }

    /// When to stop using the access token: its real expiry, less a safety margin.
    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }

    /// The scopes Google says the user granted, which may be fewer than were asked for.
    pub fn scopes(&self) -> &[String] {
        &self.scopes
    }
}

impl GoogleAuth {
    pub(crate) async fn exchange_code(
        &self,
        code: AuthorizationCode,
        verifier: PkceCodeVerifier,
        redirect: &RedirectUrl,
    ) -> CoreResult<TokenSet> {
        let response = self
            .oauth()
            .exchange_code(code)
            .set_pkce_verifier(verifier)
            .set_redirect_uri(Cow::Borrowed(redirect))
            .request_async(self.http())
            .await
            .map_err(token_error)?;
        token_set(&response, Instant::now())
    }
}

impl GoogleAuth {
    /// Swaps the refresh token for a fresh access token. `invalid_grant`, meaning the user
    /// revoked access or the grant expired, becomes `AuthError::Expired`.
    pub(crate) async fn refresh(&self, refresh_token: &Secret) -> CoreResult<AccessGrant> {
        let refresh_token = RefreshToken::new(refresh_token.expose().to_owned());
        let response = self
            .oauth()
            .exchange_refresh_token(&refresh_token)
            .request_async(self.http())
            .await
            .map_err(token_error)?;
        let lifetime = lifetime(&response);
        tracing::debug!(
            lifetime_secs = lifetime.as_secs(),
            "refreshed the access token"
        );
        Ok(AccessGrant {
            access_token: Secret::new(response.access_token().secret().as_str()),
            expires_at: Instant::now() + lifetime,
            refresh_token: response
                .refresh_token()
                .map(|token| Secret::new(token.secret().as_str())),
        })
    }

    /// Revokes the grant behind the refresh token. A token Google no longer knows counts
    /// as revoked.
    pub(crate) async fn revoke_grant(&self, refresh_token: &Secret) -> CoreResult<()> {
        let response = self
            .http()
            .post(&self.endpoints().revoke)
            .form(&[("token", refresh_token.expose())])
            .send()
            .await
            .map_err(|e| {
                let detail = error_chain(&e);
                tracing::warn!(error = %detail, "could not reach Google to revoke the grant");
                CoreError::Network(detail)
            })?;

        let status = response.status();
        if status.is_success() {
            tracing::info!("revoked the grant at Google");
            return Ok(());
        }
        let body = response.json::<ErrorBody>().await.ok();
        if status == StatusCode::BAD_REQUEST
            && body.as_ref().and_then(ErrorBody::oauth_code) == Some("invalid_token")
        {
            tracing::info!("Google had already revoked the grant");
            return Ok(());
        }
        let message = body.map(ErrorBody::message);
        tracing::warn!(%status, message, "Google refused to revoke the grant");
        Err(if status.is_client_error() {
            AuthError::Rejected.into()
        } else {
            CoreError::Network(format!("Google answered the revoke request with {status}"))
        })
    }
}

/// The access token's lifetime from now, less the safety margin.
fn lifetime(response: &BasicTokenResponse) -> Duration {
    response
        .expires_in()
        .unwrap_or_default()
        .saturating_sub(EXPIRY_MARGIN)
}

fn token_set(response: &BasicTokenResponse, received_at: Instant) -> CoreResult<TokenSet> {
    let Some(refresh_token) = response.refresh_token() else {
        tracing::warn!("Google's token response had no refresh token");
        return Err(AuthError::NoRefreshToken.into());
    };

    // Read from the response, not from what was asked for.
    let scopes: Vec<String> = response
        .scopes()
        .map(|scopes| scopes.iter().map(|scope| scope.to_string()).collect())
        .unwrap_or_default();
    let can_read = |scope: &String| scope == GMAIL_MODIFY || scope == GMAIL_READONLY;
    if !scopes.iter().any(can_read) {
        tracing::info!(?scopes, "the user did not grant read access to Gmail");
        return Err(AuthError::MissingScope.into());
    }

    let lifetime = lifetime(response);
    tracing::info!(
        scopes = scopes.len(),
        lifetime_secs = lifetime.as_secs(),
        "received tokens from Google"
    );
    Ok(TokenSet {
        access_token: response.access_token().clone(),
        refresh_token: refresh_token.clone(),
        expires_at: received_at + lifetime,
        scopes,
    })
}

fn token_error(e: TokenError) -> CoreError {
    match e {
        RequestTokenError::ServerResponse(response) => {
            tracing::warn!(
                error = %response.error(),
                description = response.error_description().map(String::as_str),
                "Google refused the token request"
            );
            match response.error() {
                // The code was used already or expired before it was exchanged.
                BasicErrorResponseType::InvalidGrant => AuthError::Expired.into(),
                _ => AuthError::Rejected.into(),
            }
        }
        RequestTokenError::Request(e) => {
            let detail = error_chain(&e);
            tracing::warn!(error = %detail, "could not reach Google's token endpoint");
            CoreError::Network(detail)
        }
        RequestTokenError::Parse(e, _body) => {
            // The body may hold tokens, and serde's message may quote it, so log only where
            // parsing stopped.
            tracing::error!(at = %e.path(), "could not parse Google's token response");
            CoreError::Network("Google's token response could not be read".to_owned())
        }
        RequestTokenError::Other(message) => {
            tracing::error!(error = %message, "unexpected token response from Google");
            CoreError::Network(message)
        }
    }
}

/// `e` and its causes joined, since oauth2's own message is just "client error".
pub(crate) fn error_chain(e: &dyn Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use oauth2::url::form_urlencoded;

    use super::*;
    use crate::test_util::{self, CLIENT_ID, CLIENT_SECRET, GOOD_TOKEN_RESPONSE};

    async fn exchange(auth: &GoogleAuth) -> CoreResult<TokenSet> {
        auth.exchange_code(
            AuthorizationCode::new("4/the-code".to_owned()),
            PkceCodeVerifier::new("the-verifier".to_owned()),
            &RedirectUrl::new("http://127.0.0.1:4567".to_owned()).unwrap(),
        )
        .await
    }

    async fn exchange_against(status: u16, body: &str) -> CoreResult<TokenSet> {
        let server = test_util::token_server(status, body).await;
        exchange(&test_util::auth_for(&server)).await
    }

    #[tokio::test]
    async fn a_good_response_gives_a_token_set() {
        let before = Instant::now();
        let tokens = exchange_against(200, GOOD_TOKEN_RESPONSE).await.unwrap();
        let after = Instant::now();

        assert_eq!(tokens.access_token().secret(), "ya29.access");
        assert_eq!(tokens.refresh_token().secret(), "1//refresh");
        assert!(tokens.scopes().iter().any(|s| s == GMAIL_MODIFY));
        assert!(tokens.scopes().iter().any(|s| s == "openid"));
        // 3599 seconds from Google, less the 60-second margin.
        let lifetime = Duration::from_secs(3539);
        assert!(tokens.expires_at() >= before + lifetime);
        assert!(tokens.expires_at() <= after + lifetime);
    }

    #[tokio::test]
    async fn the_request_carries_the_code_verifier_redirect_and_client() {
        let server = test_util::token_server(200, GOOD_TOKEN_RESPONSE).await;
        exchange(&test_util::auth_for(&server)).await.unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        let form: std::collections::HashMap<String, String> =
            form_urlencoded::parse(&requests[0].body)
                .into_owned()
                .collect();
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["code"], "4/the-code");
        assert_eq!(form["code_verifier"], "the-verifier");
        assert_eq!(form["redirect_uri"], "http://127.0.0.1:4567");
        assert_eq!(form["client_id"], CLIENT_ID);
        assert_eq!(form["client_secret"], CLIENT_SECRET);
    }

    #[tokio::test]
    async fn no_refresh_token_is_an_error() {
        let body = r#"{"access_token":"ya29.access","expires_in":3599,"token_type":"Bearer",
            "scope":"https://www.googleapis.com/auth/gmail.readonly"}"#;
        let error = exchange_against(200, body).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::NoRefreshToken));
    }

    #[tokio::test]
    async fn an_unticked_gmail_scope_is_an_error() {
        let body = r#"{"access_token":"ya29.access","expires_in":3599,"token_type":"Bearer",
            "refresh_token":"1//refresh","scope":"openid email"}"#;
        let error = exchange_against(200, body).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::MissingScope));
    }

    #[tokio::test]
    async fn no_scope_in_the_response_counts_as_missing() {
        let body = r#"{"access_token":"ya29.access","expires_in":3599,"token_type":"Bearer",
            "refresh_token":"1//refresh"}"#;
        let error = exchange_against(200, body).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::MissingScope));
    }

    #[tokio::test]
    async fn invalid_grant_means_expired() {
        let body = r#"{"error":"invalid_grant","error_description":"Bad Request"}"#;
        let error = exchange_against(400, body).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::Expired));
    }

    #[tokio::test]
    async fn other_oauth_errors_mean_rejected() {
        let body = r#"{"error":"invalid_client","error_description":"Unauthorized"}"#;
        let error = exchange_against(401, body).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::Rejected));
    }

    #[tokio::test]
    async fn a_non_json_reply_is_a_network_error() {
        let error = exchange_against(502, "<html>Bad Gateway</html>")
            .await
            .unwrap_err();
        assert!(matches!(error, CoreError::Network(_)), "{error:?}");
    }

    #[tokio::test]
    async fn an_unreachable_server_is_a_network_error() {
        // A port that was just free; wiremock pools its servers, so dropping one would not do.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let auth = GoogleAuth::with_endpoints(
            test_util::config(),
            reqwest::Client::new(),
            crate::auth::Endpoints::at(&format!("http://127.0.0.1:{port}")),
        );
        let error = exchange(&auth).await.unwrap_err();
        assert!(matches!(error, CoreError::Network(_)), "{error:?}");
    }

    #[tokio::test]
    async fn a_short_lifetime_never_goes_below_now() {
        let body = r#"{"access_token":"a","expires_in":30,"token_type":"Bearer",
            "refresh_token":"r","scope":"https://www.googleapis.com/auth/gmail.readonly"}"#;
        let before = Instant::now();
        let tokens = exchange_against(200, body).await.unwrap();
        assert!(tokens.expires_at() >= before);
        assert!(tokens.expires_at() <= Instant::now());
    }

    #[test]
    fn debug_hides_the_tokens() {
        let tokens = TokenSet {
            access_token: AccessToken::new("ya29.access".to_owned()),
            refresh_token: RefreshToken::new("1//refresh".to_owned()),
            expires_at: Instant::now(),
            scopes: vec![GMAIL_READONLY.to_owned()],
        };
        let debug = format!("{tokens:?}");
        assert!(!debug.contains("ya29.access"), "{debug}");
        assert!(!debug.contains("1//refresh"), "{debug}");
    }

    async fn refresh_against(
        status: u16,
        body: &str,
    ) -> (CoreResult<AccessGrant>, wiremock::MockServer) {
        let server = test_util::token_server(status, body).await;
        let result = test_util::auth_for(&server)
            .refresh(&Secret::new("1//stored"))
            .await;
        (result, server)
    }

    #[tokio::test]
    async fn a_refresh_gives_a_fresh_access_token() {
        let body = r#"{"access_token":"ya29.fresh","expires_in":3599,"token_type":"Bearer",
            "scope":"https://www.googleapis.com/auth/gmail.readonly"}"#;
        let before = Instant::now();
        let (result, server) = refresh_against(200, body).await;
        let grant = result.unwrap();

        assert_eq!(grant.access_token, Secret::new("ya29.fresh"));
        assert_eq!(grant.refresh_token, None);
        assert!(grant.expires_at >= before + Duration::from_secs(3539));

        let requests = server.received_requests().await.unwrap();
        let form: std::collections::HashMap<String, String> =
            form_urlencoded::parse(&requests[0].body)
                .into_owned()
                .collect();
        assert_eq!(form["grant_type"], "refresh_token");
        assert_eq!(form["refresh_token"], "1//stored");
        assert_eq!(form["client_id"], CLIENT_ID);
        assert_eq!(form["client_secret"], CLIENT_SECRET);
    }

    #[tokio::test]
    async fn a_rotated_refresh_token_is_handed_back() {
        let body = r#"{"access_token":"ya29.fresh","expires_in":3599,"token_type":"Bearer",
            "refresh_token":"1//rotated"}"#;
        let (result, _) = refresh_against(200, body).await;
        assert_eq!(
            result.unwrap().refresh_token,
            Some(Secret::new("1//rotated"))
        );
    }

    #[tokio::test]
    async fn a_revoked_grant_refreshes_as_expired() {
        let body =
            r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#;
        let (result, _) = refresh_against(400, body).await;
        assert_eq!(result, Err(CoreError::Auth(AuthError::Expired)));
    }

    async fn revoke_against(status: u16, body: &str) -> (CoreResult<()>, wiremock::MockServer) {
        let server = wiremock::MockServer::start().await;
        test_util::mount(&server, "POST", "/revoke", status, body).await;
        let result = test_util::auth_for(&server)
            .revoke_grant(&Secret::new("1//stored"))
            .await;
        (result, server)
    }

    #[tokio::test]
    async fn a_revoke_sends_the_refresh_token() {
        let (result, server) = revoke_against(200, "{}").await;
        assert_eq!(result, Ok(()));
        let requests = server.received_requests().await.unwrap();
        let form: std::collections::HashMap<String, String> =
            form_urlencoded::parse(&requests[0].body)
                .into_owned()
                .collect();
        assert_eq!(form["token"], "1//stored");
    }

    #[tokio::test]
    async fn an_already_revoked_token_counts_as_revoked() {
        let body = r#"{"error":"invalid_token","error_description":"Token expired or revoked"}"#;
        let (result, _) = revoke_against(400, body).await;
        assert_eq!(result, Ok(()));
    }

    #[tokio::test]
    async fn another_refusal_to_revoke_is_rejected() {
        let body = r#"{"error":"invalid_request","error_description":"Bad Request"}"#;
        let (result, _) = revoke_against(400, body).await;
        assert_eq!(result, Err(CoreError::Auth(AuthError::Rejected)));
    }

    #[tokio::test]
    async fn a_revoke_server_error_is_a_network_error() {
        let (result, _) = revoke_against(503, "unavailable").await;
        assert!(matches!(result, Err(CoreError::Network(_))), "{result:?}");
    }
}
