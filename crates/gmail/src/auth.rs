//! Google sign-in: the auth URL (step 03), the code exchange (step 05), the profile
//! (step 07) and token refresh (step 09) all hang off [`GoogleAuth`], which is core's
//! `AuthProvider` for Gmail.

use std::borrow::Cow;
use std::time::Duration;

use oauth2::basic::BasicClient;
use oauth2::url::Url;
use oauth2::{
    AuthType, AuthUrl, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenUrl,
};
use paperplane_core::{
    AccessGrant, AccountStatus, AuthError, AuthProvider, CoreResult, LoginOutcome, LoginSession,
    NewAccount, ProviderFuture, ProviderKind, Secret,
};

use crate::config::GoogleClientConfig;
use crate::loopback::{Browser, Loopback};
use crate::profile::{GMAIL_PROFILE_URL, Profile, USERINFO_URL};
use crate::token::{GMAIL_MODIFY, REVOKE_URL, TokenSet};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// How long a login waits for the user to finish in the browser.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const SCOPES: [&str; 4] = ["openid", "email", "profile", GMAIL_MODIFY];

type OAuthClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

#[derive(Debug, Clone)]
pub(crate) struct Endpoints {
    pub(crate) token: String,
    pub(crate) userinfo: String,
    pub(crate) gmail_profile: String,
    pub(crate) revoke: String,
}

impl Endpoints {
    fn google() -> Self {
        Self {
            token: TOKEN_URL.to_owned(),
            userinfo: USERINFO_URL.to_owned(),
            gmail_profile: GMAIL_PROFILE_URL.to_owned(),
            revoke: REVOKE_URL.to_owned(),
        }
    }

    /// Every endpoint under `base`, at the same paths a fake server mounts them.
    #[cfg(test)]
    pub(crate) fn at(base: &str) -> Self {
        Self {
            token: format!("{base}/token"),
            userinfo: format!("{base}/userinfo"),
            gmail_profile: format!("{base}/gmail/v1/users/me/profile"),
            revoke: format!("{base}/revoke"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GoogleAuth {
    oauth: OAuthClient,
    http: reqwest::Client,
    endpoints: Endpoints,
}

impl GoogleAuth {
    pub fn new(config: GoogleClientConfig, http: reqwest::Client) -> Self {
        Self::with_endpoints(config, http, Endpoints::google())
    }

    pub(crate) fn with_endpoints(
        config: GoogleClientConfig,
        http: reqwest::Client,
        endpoints: Endpoints,
    ) -> Self {
        // The redirect URL is left unset here: each login picks its own loopback port.
        let oauth = BasicClient::new(ClientId::new(config.client_id().to_owned()))
            .set_client_secret(ClientSecret::new(config.client_secret().to_owned()))
            // Credentials in the form body, as Google's own examples send them.
            .set_auth_type(AuthType::RequestBody)
            .set_auth_uri(AuthUrl::new(AUTH_URL.to_owned()).expect("AUTH_URL is a valid URL"))
            .set_token_uri(TokenUrl::new(endpoints.token.clone()).expect("the token URL is valid"));
        Self {
            oauth,
            http,
            endpoints,
        }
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

    pub(crate) fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    /// Opens a loopback listener and returns the consent URL to open in the browser, plus
    /// the login waiting on it. `login_hint` pre-selects the account when signing a known
    /// one in again.
    pub async fn start_login(&self, login_hint: Option<&str>) -> CoreResult<(Url, PendingLogin)> {
        let loopback = Loopback::bind().await?;
        // 127.0.0.1, not localhost, as Google recommends for loopback redirects.
        let redirect = RedirectUrl::new(format!("http://127.0.0.1:{}", loopback.port()))
            .expect("a loopback URL with a port is valid");
        let (url, state, verifier) = self.consent_url(&redirect, &SCOPES, login_hint);
        let pending = PendingLogin {
            auth: self.clone(),
            loopback,
            state,
            verifier,
            redirect,
        };
        Ok((url, pending))
    }

    /// Where to ask for `scopes`, and the secrets that go with the answer.
    fn consent_url(
        &self,
        redirect: &RedirectUrl,
        scopes: &[&str],
        login_hint: Option<&str>,
    ) -> (Url, CsrfToken, PkceCodeVerifier) {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let mut request = self
            .oauth
            .authorize_url(CsrfToken::new_random)
            .set_redirect_uri(Cow::Borrowed(redirect))
            .add_scopes(scopes.iter().map(|scope| Scope::new((*scope).to_owned())))
            .set_pkce_challenge(challenge)
            // `offline` is what makes Google return a refresh token, and `consent` makes it
            // return one again when an account that already granted access signs in.
            .add_extra_param("access_type", "offline")
            .add_extra_param("prompt", "consent");
        if let Some(hint) = login_hint {
            request = request.add_extra_param("login_hint", hint);
        }
        let (url, state) = request.url();
        (url, state, verifier)
    }
}

impl AuthProvider for GoogleAuth {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gmail
    }

    fn begin_login(&self, login_hint: Option<String>) -> ProviderFuture<LoginSession> {
        let auth = self.clone();
        Box::pin(async move {
            let (url, pending) = auth.start_login(login_hint.as_deref()).await?;
            Ok(LoginSession::new(url.to_string(), pending.finish()))
        })
    }

    fn refresh_access_token(&self, refresh_token: Secret) -> ProviderFuture<AccessGrant> {
        let auth = self.clone();
        Box::pin(async move { auth.refresh(&refresh_token).await })
    }

    fn revoke(&self, refresh_token: Secret) -> ProviderFuture<()> {
        let auth = self.clone();
        Box::pin(async move { auth.revoke_grant(&refresh_token).await })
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
    /// Waits up to five minutes for the browser to come back with the code, swaps the code
    /// for tokens, and checks who signed in. A user who left Gmail out is asked once more.
    pub async fn finish(self) -> CoreResult<LoginOutcome> {
        let auth = self.auth.clone();
        let mut browser = None;
        let result = self.authorize(&mut browser).await;
        if let Some(browser) = browser {
            browser.show_result(result.as_ref().map(|_| ())).await;
        }
        let (tokens, profile) = result?;
        let avatar = match profile.picture() {
            Some(url) => auth.fetch_avatar(url).await,
            None => None,
        };
        // The access token is dropped here; token refresh (step 09) gets fresh ones.
        Ok(LoginOutcome {
            account: NewAccount {
                provider: ProviderKind::Gmail,
                email: profile.email().to_owned(),
                display_name: profile.display_name().map(str::to_owned),
                avatar,
                scopes: tokens.scopes().to_vec(),
                status: AccountStatus::Active,
            },
            refresh_token: Secret::new(tokens.refresh_token().secret().as_str()),
        })
    }

    /// Leaves in `browser` the tab that still needs to hear the result.
    async fn authorize(self, browser: &mut Option<Browser>) -> CoreResult<(TokenSet, Profile)> {
        let mut tokens = self
            .next_tokens(&self.state, &self.verifier, browser)
            .await?;
        let identity = self.auth.fetch_identity(tokens.access_token()).await?;

        if !tokens.can_read_mail() {
            // Easy to miss: next to the sign-in scopes, Gmail is a box the user has to tick.
            // Asked for alone, it is a plain yes or no.
            tracing::info!("the user left out access to Gmail, so asking for it alone");
            let (url, state, verifier) =
                self.auth
                    .consent_url(&self.redirect, &[GMAIL_MODIFY], Some(&identity.email));
            if let Some(browser) = browser.take() {
                browser.send_to(&url).await;
            }
            tokens = self.next_tokens(&state, &verifier, browser).await?;
            if !tokens.can_read_mail() {
                tracing::info!("the user left out access to Gmail again");
                return Err(AuthError::MissingScope.into());
            }
        }

        let profile = self
            .auth
            .fetch_profile(identity, tokens.access_token())
            .await?;
        Ok((tokens, profile))
    }

    async fn next_tokens(
        &self,
        state: &CsrfToken,
        verifier: &PkceCodeVerifier,
        browser: &mut Option<Browser>,
    ) -> CoreResult<TokenSet> {
        let (code, tab) = self.loopback.wait_for_code(state, LOGIN_TIMEOUT).await?;
        *browser = Some(tab);
        let verifier = PkceCodeVerifier::new(verifier.secret().clone());
        self.auth
            .exchange_code(code, verifier, &self.redirect)
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::test_util::{self, CLIENT_ID};

    fn auth() -> GoogleAuth {
        GoogleAuth::new(test_util::config(), reqwest::Client::new())
    }

    fn query(url: &Url) -> HashMap<String, String> {
        url.query_pairs().into_owned().collect()
    }

    #[tokio::test]
    async fn the_url_points_at_google_consent() {
        let (url, _) = auth().start_login(None).await.unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        assert_eq!(url.path(), "/o/oauth2/v2/auth");
    }

    #[tokio::test]
    async fn the_url_carries_every_parameter() {
        let (url, pending) = auth().start_login(None).await.unwrap();
        let q = query(&url);

        assert_eq!(q["client_id"], CLIENT_ID);
        assert_eq!(q["response_type"], "code");
        let port = pending.loopback.port();
        assert_eq!(q["redirect_uri"], format!("http://127.0.0.1:{port}"));
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["prompt"], "consent");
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
        let (url, pending) = auth().start_login(None).await.unwrap();
        let q = query(&url);
        let expected = PkceCodeChallenge::from_code_verifier_sha256(&pending.verifier);
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], expected.as_str());
        // The verifier itself stays in memory.
        assert!(!url.as_str().contains(pending.verifier.secret()));
    }

    #[tokio::test]
    async fn the_pending_login_keeps_the_same_redirect() {
        let (url, pending) = auth().start_login(None).await.unwrap();
        assert_eq!(query(&url)["redirect_uri"], pending.redirect.as_str());
    }

    #[tokio::test]
    async fn a_login_hint_is_passed_through() {
        let (url, _) = auth().start_login(Some("ada@example.com")).await.unwrap();
        assert_eq!(query(&url)["login_hint"], "ada@example.com");
    }

    #[tokio::test]
    async fn each_login_gets_a_fresh_state_and_verifier() {
        let auth = auth();
        let (_, first) = auth.start_login(None).await.unwrap();
        let (_, second) = auth.start_login(None).await.unwrap();
        assert_ne!(first.state.secret(), second.state.secret());
        assert_ne!(first.verifier.secret(), second.verifier.secret());
    }

    #[tokio::test]
    async fn debug_hides_the_login_secrets() {
        let (_, pending) = auth().start_login(None).await.unwrap();
        let debug = format!("{pending:?} {:?}", auth());
        assert!(
            !debug.contains(pending.verifier.secret().as_str()),
            "{debug}"
        );
        assert!(!debug.contains(pending.state.secret().as_str()), "{debug}");
        assert!(!debug.contains("s3cret"), "{debug}");
    }

    /// Plays the browser: sends Google's redirect for `url` to the loopback listener, and
    /// returns what it answers.
    fn redirect_browser(url: &Url) -> tokio::task::JoinHandle<String> {
        redirect_with(url, "code=4%2Fabc&scope=email")
    }

    fn redirect_with(url: &Url, answer: &str) -> tokio::task::JoinHandle<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let q = query(url);
        let redirect = Url::parse(&q["redirect_uri"]).unwrap();
        let target = format!("/?state={}&{answer}", q["state"]);
        tokio::spawn(async move {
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
            response
        })
    }

    /// The consent page the browser is sent on to.
    fn next_page(response: &str) -> Url {
        assert!(response.starts_with("HTTP/1.1 302 "), "{response}");
        let location = response
            .lines()
            .find_map(|line| line.strip_prefix("Location: "));
        Url::parse(location.unwrap()).unwrap()
    }

    const WITHOUT_GMAIL: &str = r#"{"access_token":"ya29.identity","expires_in":3599,
        "refresh_token":"1//identity","scope":"openid email profile","token_type":"Bearer"}"#;
    const ONLY_GMAIL: &str = r#"{"access_token":"ya29.gmail","expires_in":3599,
        "refresh_token":"1//gmail","token_type":"Bearer",
        "scope":"https://www.googleapis.com/auth/gmail.modify"}"#;

    #[tokio::test]
    async fn leaving_out_gmail_asks_for_it_alone_in_the_same_tab() {
        let server = test_util::google_server_with(&[WITHOUT_GMAIL, ONLY_GMAIL]).await;
        let auth = test_util::auth_for(&server);
        let (first, pending) = auth.start_login(None).await.unwrap();
        let login = tokio::spawn(pending.finish());

        let second = next_page(&redirect_browser(&first).await.unwrap());
        let (before, after) = (query(&first), query(&second));
        assert_eq!(after["scope"], GMAIL_MODIFY);
        assert_eq!(after["login_hint"], "ada@example.com");
        assert_eq!(after["redirect_uri"], before["redirect_uri"]);
        assert_ne!(after["state"], before["state"]);
        assert_ne!(after["code_challenge"], before["code_challenge"]);

        let page = redirect_browser(&second).await.unwrap();
        assert!(page.contains("You're signed in."), "{page}");
        let outcome = login.await.unwrap().unwrap();
        let name = outcome.account.display_name.as_deref();
        assert_eq!(name, Some("Ada Lovelace"));
        assert!(outcome.account.avatar.is_some());
        assert_eq!(outcome.account.scopes, [GMAIL_MODIFY]);
        assert_eq!(outcome.refresh_token.expose(), "1//gmail");

        // Each token can only do its own part.
        let requests = server.received_requests().await.unwrap();
        let token_for = |path: &str| {
            let request = requests.iter().find(|r| r.url.path() == path).unwrap();
            request.headers["authorization"].to_str().unwrap()
        };
        assert_eq!(token_for("/userinfo"), "Bearer ya29.identity");
        let mailbox = token_for("/gmail/v1/users/me/profile");
        assert_eq!(mailbox, "Bearer ya29.gmail");
        let verifiers: Vec<String> = requests
            .iter()
            .filter(|r| r.url.path() == "/token")
            .map(|r| {
                let form = oauth2::url::form_urlencoded::parse(&r.body);
                let verifier = form.into_owned().find(|(key, _)| key == "code_verifier");
                let verifier = PkceCodeVerifier::new(verifier.unwrap().1);
                let challenge = PkceCodeChallenge::from_code_verifier_sha256(&verifier);
                challenge.as_str().to_owned()
            })
            .collect();
        let challenges = [&before, &after].map(|q| q["code_challenge"].clone());
        assert_eq!(verifiers, challenges);
    }

    #[tokio::test]
    async fn leaving_out_gmail_twice_fails_and_says_so() {
        let server = test_util::google_server_with(&[WITHOUT_GMAIL, WITHOUT_GMAIL]).await;
        let auth = test_util::auth_for(&server);
        let (first, pending) = auth.start_login(None).await.unwrap();
        let login = tokio::spawn(pending.finish());
        let second = next_page(&redirect_browser(&first).await.unwrap());
        let page = redirect_browser(&second).await.unwrap();
        assert!(page.contains("needs permission"), "{page}");
        let error = login.await.unwrap().unwrap_err();
        assert_eq!(error, AuthError::MissingScope.into());
    }

    #[tokio::test]
    async fn refusing_gmail_on_the_second_page_cancels() {
        let server = test_util::google_server_with(&[WITHOUT_GMAIL]).await;
        let auth = test_util::auth_for(&server);
        let (first, pending) = auth.start_login(None).await.unwrap();
        let login = tokio::spawn(pending.finish());
        let second = next_page(&redirect_browser(&first).await.unwrap());
        let page = redirect_with(&second, "error=access_denied").await.unwrap();
        assert!(page.contains("Sign-in was cancelled."), "{page}");
        let error = login.await.unwrap().unwrap_err();
        assert_eq!(error, AuthError::Denied.into());
    }

    #[tokio::test]
    async fn a_failed_exchange_does_not_say_signed_in() {
        let server = test_util::token_server(400, r#"{"error":"invalid_grant"}"#).await;
        let auth = test_util::auth_for(&server);
        let (url, pending) = auth.start_login(None).await.unwrap();
        let browser = redirect_browser(&url);
        let error = pending.finish().await.unwrap_err();
        assert_eq!(error, AuthError::Expired.into());
        let page = browser.await.unwrap();
        assert!(page.contains("Your sign-in has expired"), "{page}");
        assert!(!page.contains("You're signed in."), "{page}");
    }

    #[tokio::test]
    async fn a_login_runs_from_consent_url_to_a_checked_account() {
        let server = test_util::google_server().await;
        let (url, pending) = test_util::auth_for(&server)
            .start_login(None)
            .await
            .unwrap();
        let browser = redirect_browser(&url);

        let outcome = pending.finish().await.unwrap();
        browser.await.unwrap();

        assert_eq!(outcome.account.provider, ProviderKind::Gmail);
        assert_eq!(outcome.account.email, "ada@example.com");
        assert_eq!(
            outcome.account.display_name.as_deref(),
            Some("Ada Lovelace")
        );
        assert_eq!(outcome.account.status, AccountStatus::Active);
        assert_eq!(
            outcome.account.avatar.as_ref().map(|a| a.bytes()),
            Some(test_util::AVATAR_PNG)
        );
        assert!(outcome.account.scopes.iter().any(|s| s == GMAIL_MODIFY));
        assert_eq!(outcome.refresh_token.expose(), "1//refresh");

        // The token request repeats the consent URL's redirect and sends the code it got.
        let requests = server.received_requests().await.unwrap();
        let token_request = requests.iter().find(|r| r.url.path() == "/token").unwrap();
        let form: HashMap<String, String> =
            oauth2::url::form_urlencoded::parse(&token_request.body)
                .into_owned()
                .collect();
        assert_eq!(form["redirect_uri"], query(&url)["redirect_uri"]);
        assert_eq!(form["code"], "4/abc");
    }

    #[tokio::test]
    async fn as_an_auth_provider_it_is_gmail_and_hands_out_the_consent_url() {
        let server = test_util::google_server().await;
        let provider: std::sync::Arc<dyn AuthProvider> =
            std::sync::Arc::new(test_util::auth_for(&server));
        assert_eq!(provider.kind(), ProviderKind::Gmail);

        let session = provider
            .begin_login(Some("ada@example.com".to_owned()))
            .await
            .unwrap();
        let url = Url::parse(session.url()).unwrap();
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        assert_eq!(query(&url)["login_hint"], "ada@example.com");

        let browser = redirect_browser(&url);
        let outcome = session.finish().await.unwrap();
        browser.await.unwrap();
        assert_eq!(outcome.account.email, "ada@example.com");
    }

    /// Run by hand to check a real sign-in through to the checked account:
    /// `PAPERPLANE_GOOGLE_CLIENT=<path to google-client.toml> cargo test -p paperplane-gmail
    /// -- --ignored --nocapture manual`
    #[tokio::test]
    #[ignore = "opens a browser for a real Google sign-in"]
    async fn manual_google_sign_in_returns_the_account() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter("paperplane_gmail=debug")
            .with_test_writer()
            .try_init();
        let path = std::env::var("PAPERPLANE_GOOGLE_CLIENT").unwrap();
        let config = GoogleClientConfig::load(path.as_ref()).unwrap().unwrap();
        let auth = GoogleAuth::new(config, reqwest::Client::new());
        let (url, pending) = auth.start_login(None).await.unwrap();
        eprintln!("If no browser opens, visit:\n{url}");
        let _ = std::process::Command::new("open")
            .arg(url.as_str())
            .status();
        let outcome = pending.finish().await.unwrap();
        // Only the email: never a token, nor more of the account than needed.
        eprintln!("Signed in as {}.", outcome.account.email);
    }
}
