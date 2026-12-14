//! Google sign-in: the auth URL (step 03), the code exchange (step 05) and token refresh
//! (step 09) all hang off [`GoogleAuth`].

use std::borrow::Cow;
use std::time::Duration;

use oauth2::basic::BasicClient;
use oauth2::url::Url;
use oauth2::{
    AuthType, AuthUrl, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenUrl,
};
use paperplane_core::CoreResult;

use crate::config::GoogleClientConfig;
use crate::loopback::Loopback;
use crate::token::{GMAIL_READONLY, TokenSet};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// How long a login waits for the user to finish in the browser.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const SCOPES: [&str; 4] = ["openid", "email", "profile", GMAIL_READONLY];

// Auth and token endpoints set; device, introspection and revocation not.
type OAuthClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

#[derive(Debug, Clone)]
pub struct GoogleAuth {
    oauth: OAuthClient,
    http: reqwest::Client,
}

impl GoogleAuth {
    pub fn new(config: GoogleClientConfig, http: reqwest::Client) -> Self {
        Self::with_token_url(config, http, TOKEN_URL)
    }

    /// Lets tests point token calls at a fake server.
    pub(crate) fn with_token_url(
        config: GoogleClientConfig,
        http: reqwest::Client,
        token_url: &str,
    ) -> Self {
        // The redirect URL is left unset here: each login picks its own loopback port.
        let oauth = BasicClient::new(ClientId::new(config.client_id().to_owned()))
            .set_client_secret(ClientSecret::new(config.client_secret().to_owned()))
            // Credentials in the form body, as Google's own examples send them.
            .set_auth_type(AuthType::RequestBody)
            .set_auth_uri(AuthUrl::new(AUTH_URL.to_owned()).expect("AUTH_URL is a valid URL"))
            .set_token_uri(TokenUrl::new(token_url.to_owned()).expect("the token URL is valid"));
        Self { oauth, http }
    }

    pub fn client_id(&self) -> &str {
        self.oauth.client_id().as_str()
    }

    pub(crate) fn oauth(&self) -> &OAuthClient {
        &self.oauth
    }

    /// The app's shared client, which does not follow redirects, as the oauth2 docs advise.
    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Opens a loopback listener and returns the consent URL to open in the browser, plus
    /// the login waiting on it. `login_hint` pre-selects the account when signing a known
    /// one in again.
    pub async fn begin_login(&self, login_hint: Option<&str>) -> CoreResult<(Url, PendingLogin)> {
        let loopback = Loopback::bind().await?;
        // 127.0.0.1, not localhost, as Google recommends for loopback redirects.
        let redirect = RedirectUrl::new(format!("http://127.0.0.1:{}", loopback.port()))
            .expect("a loopback URL with a port is valid");
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();

        let mut request = self
            .oauth
            .authorize_url(CsrfToken::new_random)
            .set_redirect_uri(Cow::Borrowed(&redirect))
            .add_scopes(SCOPES.map(|scope| Scope::new(scope.to_owned())))
            .set_pkce_challenge(challenge)
            // `offline` is what makes Google return a refresh token, and `consent` makes it
            // return one again when an account that already granted access signs in.
            .add_extra_param("access_type", "offline")
            .add_extra_param("prompt", "consent")
            .add_extra_param("include_granted_scopes", "true");
        if let Some(hint) = login_hint {
            request = request.add_extra_param("login_hint", hint);
        }
        let (url, state) = request.url();

        let pending = PendingLogin {
            auth: self.clone(),
            loopback,
            state,
            verifier,
            redirect,
        };
        Ok((url, pending))
    }
}

/// A login waiting for Google's redirect. It lives in memory only, for one login, and
/// dropping it cancels the login and frees the port.
#[derive(Debug)]
pub struct PendingLogin {
    auth: GoogleAuth,
    loopback: Loopback,
    state: CsrfToken,
    verifier: PkceCodeVerifier,
    // The token request must repeat the exact redirect URL the consent URL used.
    redirect: RedirectUrl,
}

impl PendingLogin {
    /// Waits up to five minutes for the browser to come back with the code, then swaps the
    /// code for tokens.
    pub async fn finish(self) -> CoreResult<TokenSet> {
        let code = self
            .loopback
            .wait_for_code(&self.state, LOGIN_TIMEOUT)
            .await?;
        // Free the port before the token call.
        drop(self.loopback);
        self.auth
            .exchange_code(code, self.verifier, &self.redirect)
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::test_util::{self, CLIENT_ID, GOOD_TOKEN_RESPONSE};

    fn auth() -> GoogleAuth {
        GoogleAuth::new(test_util::config(), reqwest::Client::new())
    }

    fn query(url: &Url) -> HashMap<String, String> {
        url.query_pairs().into_owned().collect()
    }

    #[tokio::test]
    async fn the_url_points_at_google_consent() {
        let (url, _) = auth().begin_login(None).await.unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        assert_eq!(url.path(), "/o/oauth2/v2/auth");
    }

    #[tokio::test]
    async fn the_url_carries_every_parameter() {
        let (url, pending) = auth().begin_login(None).await.unwrap();
        let q = query(&url);

        assert_eq!(q["client_id"], CLIENT_ID);
        assert_eq!(q["response_type"], "code");
        let port = pending.loopback.port();
        assert_eq!(q["redirect_uri"], format!("http://127.0.0.1:{port}"));
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["prompt"], "consent");
        assert_eq!(q["include_granted_scopes"], "true");
        assert_eq!(q["state"], *pending.state.secret());

        let mut scopes: Vec<&str> = q["scope"].split(' ').collect();
        scopes.sort_unstable();
        let mut expected = SCOPES.to_vec();
        expected.sort_unstable();
        assert_eq!(scopes, expected);

        // The secret never goes in the URL.
        assert!(!url.as_str().contains("s3cret"), "{url}");
        assert!(!q.contains_key("login_hint"));
    }

    #[tokio::test]
    async fn the_challenge_is_the_s256_hash_of_the_kept_verifier() {
        let (url, pending) = auth().begin_login(None).await.unwrap();
        let q = query(&url);
        let expected = PkceCodeChallenge::from_code_verifier_sha256(&pending.verifier);
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], expected.as_str());
        // The verifier itself stays in memory.
        assert!(!url.as_str().contains(pending.verifier.secret()));
    }

    #[tokio::test]
    async fn the_pending_login_keeps_the_same_redirect() {
        let (url, pending) = auth().begin_login(None).await.unwrap();
        assert_eq!(query(&url)["redirect_uri"], pending.redirect.as_str());
    }

    #[tokio::test]
    async fn a_login_hint_is_passed_through() {
        let (url, _) = auth().begin_login(Some("ada@example.com")).await.unwrap();
        assert_eq!(query(&url)["login_hint"], "ada@example.com");
    }

    #[tokio::test]
    async fn each_login_gets_a_fresh_state_and_verifier() {
        let auth = auth();
        let (_, first) = auth.begin_login(None).await.unwrap();
        let (_, second) = auth.begin_login(None).await.unwrap();
        assert_ne!(first.state.secret(), second.state.secret());
        assert_ne!(first.verifier.secret(), second.verifier.secret());
    }

    #[tokio::test]
    async fn debug_hides_the_login_secrets() {
        let (_, pending) = auth().begin_login(None).await.unwrap();
        let debug = format!("{pending:?} {:?}", auth());
        assert!(
            !debug.contains(pending.verifier.secret().as_str()),
            "{debug}"
        );
        assert!(!debug.contains(pending.state.secret().as_str()), "{debug}");
        assert!(!debug.contains("s3cret"), "{debug}");
    }

    #[tokio::test]
    async fn a_login_runs_from_consent_url_to_tokens() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server = test_util::token_server(200, GOOD_TOKEN_RESPONSE).await;
        let (url, pending) = test_util::auth_for(&server)
            .begin_login(None)
            .await
            .unwrap();
        let q = query(&url);
        let redirect = Url::parse(&q["redirect_uri"]).unwrap();
        let target = format!("/?state={}&code=4%2Fabc&scope=email", q["state"]);
        let browser = tokio::spawn(async move {
            let mut stream = tokio::net::TcpStream::connect((
                redirect.host_str().unwrap(),
                redirect.port().unwrap(),
            ))
            .await
            .unwrap();
            let request = format!("GET {target} HTTP/1.1\r\n\r\n");
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).await.unwrap();
        });

        let tokens = pending.finish().await.unwrap();
        assert_eq!(tokens.refresh_token().secret(), "1//refresh");
        browser.await.unwrap();

        // The token request repeats the consent URL's redirect and sends the code it got.
        let requests = server.received_requests().await.unwrap();
        let form: HashMap<String, String> = oauth2::url::form_urlencoded::parse(&requests[0].body)
            .into_owned()
            .collect();
        assert_eq!(form["redirect_uri"], q["redirect_uri"]);
        assert_eq!(form["code"], "4/abc");
    }

    /// Run by hand to check a real sign-in through to Google's tokens:
    /// `PAPERPLANE_GOOGLE_CLIENT=<path to google-client.toml> cargo test -p paperplane-gmail
    /// -- --ignored --nocapture manual`
    #[tokio::test]
    #[ignore = "opens a browser for a real Google sign-in"]
    async fn manual_google_sign_in_returns_tokens() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter("paperplane_gmail=debug")
            .with_test_writer()
            .try_init();
        let path = std::env::var("PAPERPLANE_GOOGLE_CLIENT").unwrap();
        let config = GoogleClientConfig::load(path.as_ref()).unwrap().unwrap();
        let auth = GoogleAuth::new(config, reqwest::Client::new());
        let (url, pending) = auth.begin_login(None).await.unwrap();
        eprintln!("If no browser opens, visit:\n{url}");
        let _ = std::process::Command::new("open")
            .arg(url.as_str())
            .status();
        let tokens = pending.finish().await.unwrap();
        // Never print a token itself.
        let lifetime = tokens
            .expires_at()
            .saturating_duration_since(std::time::Instant::now());
        eprintln!(
            "Received tokens. Scopes: {:?}. Access token good for {}s.",
            tokens.scopes(),
            lifetime.as_secs()
        );
    }
}
