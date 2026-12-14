//! Swapping the authorization code for tokens. Refreshing them comes in step 09.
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
use paperplane_core::{AuthError, CoreError, CoreResult};

use crate::auth::GoogleAuth;

/// The one scope Paperplane cannot work without. Users can untick it on the consent screen.
pub(crate) const GMAIL_READONLY: &str = "https://www.googleapis.com/auth/gmail.readonly";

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
    if !scopes.iter().any(|scope| scope == GMAIL_READONLY) {
        tracing::info!(?scopes, "the user did not grant read access to Gmail");
        return Err(AuthError::MissingScope.into());
    }

    let lifetime = response
        .expires_in()
        .unwrap_or_default()
        .saturating_sub(EXPIRY_MARGIN);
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
fn error_chain(e: &dyn Error) -> String {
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
        assert!(tokens.scopes().iter().any(|s| s == GMAIL_READONLY));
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
        let auth = GoogleAuth::with_token_url(
            test_util::config(),
            reqwest::Client::new(),
            &format!("http://127.0.0.1:{port}/token"),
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
}
