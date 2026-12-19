//! The `127.0.0.1` listener that catches Google's redirect after consent.
//!
//! Each connection is handled in its own task, because browsers open spare connections
//! that may never send a request, and one of those must not hold up the real redirect.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use oauth2::url::{Url, form_urlencoded};
use oauth2::{AuthorizationCode, CsrfToken};
use paperplane_core::{AuthError, CoreError, CoreResult};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

/// The most of a request we read: the request line and headers, which a GET is all of.
const MAX_REQUEST_BYTES: u64 = 16 * 1024;

/// How long one connection may take to send its request before it is dropped.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

const SIGNED_IN: &str = "You're signed in.";
const CLOSE_TAB: &str = "You can close this tab and return to Paperplane.";

#[derive(Debug)]
pub(crate) struct Loopback {
    listener: TcpListener,
    port: u16,
}

impl Loopback {
    /// Binds `127.0.0.1` on a free port the OS picks.
    pub(crate) async fn bind() -> CoreResult<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .map_err(|e| listener_error("could not open the sign-in listener", &e))?;
        let port = listener
            .local_addr()
            .map_err(|e| listener_error("could not read the sign-in listener's port", &e))?
            .port();
        tracing::debug!(port, "sign-in listener ready");
        Ok(Self { listener, port })
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// Waits for the redirect that carries `expected` as its state, and returns its code and
    /// the browser, which still needs an answer. Any other path gets a 404 and the wait goes
    /// on. Dropping the future stops the wait.
    pub(crate) async fn wait_for_code(
        &self,
        expected: &CsrfToken,
        timeout: Duration,
    ) -> CoreResult<(AuthorizationCode, Browser)> {
        match tokio::time::timeout(timeout, self.accept_until_redirect(expected)).await {
            Ok(result) => result,
            Err(_) => {
                tracing::info!("sign-in timed out waiting for the browser");
                Err(AuthError::TimedOut.into())
            }
        }
    }

    async fn accept_until_redirect(
        &self,
        expected: &CsrfToken,
    ) -> CoreResult<(AuthorizationCode, Browser)> {
        // Dropping the set when this returns aborts any connection still being read.
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => {
                    let (stream, _) = accepted
                        .map_err(|e| listener_error("the sign-in listener failed", &e))?;
                    connections.spawn(handle_connection(stream, expected.clone()));
                }
                // Matched in the body: a refuted pattern here would switch the branch off
                // until the next accept, stranding a redirect that already finished.
                Some(joined) = connections.join_next() => {
                    if let Ok(Some(result)) = joined {
                        return result;
                    }
                }
            }
        }
    }
}

/// The tab that brought the code, waiting to hear how the sign-in went.
#[derive(Debug)]
pub(crate) struct Browser(TcpStream);

impl Browser {
    pub(crate) async fn show_result(mut self, result: Result<(), &CoreError>) {
        show_result(&mut self.0, result).await;
    }

    pub(crate) async fn send_to(mut self, url: &Url) {
        let head = format!("HTTP/1.1 302 Found\r\nLocation: {url}");
        write_response(&mut self.0, &head, "").await;
    }
}

/// What one request to the listener turned out to be.
#[derive(Debug)]
enum Request {
    /// Not the redirect, such as `/favicon.ico`: answer 404 and keep waiting.
    Other,
    /// The redirect, which ends the login either way.
    Redirect(CoreResult<AuthorizationCode>),
}

/// Handles one connection, returning the login's result if it was the redirect. Only a
/// redirect with a code is left unanswered.
async fn handle_connection(
    mut stream: TcpStream,
    expected: CsrfToken,
) -> Option<CoreResult<(AuthorizationCode, Browser)>> {
    let target = match tokio::time::timeout(READ_TIMEOUT, read_target(&mut stream)).await {
        Ok(Ok(Some(target))) => target,
        // Closed, too slow, not HTTP or not a GET: nothing to answer.
        _ => return None,
    };
    match parse_request(&target, &expected) {
        Request::Other => {
            respond(&mut stream, "404 Not Found", "Not found.").await;
            None
        }
        Request::Redirect(Ok(code)) => Some(Ok((code, Browser(stream)))),
        Request::Redirect(Err(e)) => {
            show_result(&mut stream, Err(&e)).await;
            Some(Err(e))
        }
    }
}

/// Reads the request head and returns the target of a GET, such as `/?code=...`.
async fn read_target(stream: &mut TcpStream) -> io::Result<Option<String>> {
    let mut reader = BufReader::new(stream.take(MAX_REQUEST_BYTES));
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let mut parts = line.split_whitespace();
    let target = match (parts.next(), parts.next()) {
        (Some("GET"), Some(target)) => Some(target.to_owned()),
        _ => None,
    };
    // Read the headers too: closing a socket with unread data sends a reset, and the browser
    // would show a connection error instead of the page.
    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 || line.trim_end().is_empty() {
            break;
        }
    }
    Ok(target)
}

fn parse_request(target: &str, expected: &CsrfToken) -> Request {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    // The redirect URL has no path, so the browser asks for `/`.
    if path != "/" {
        return Request::Other;
    }

    let mut code = None;
    let mut state = None;
    let mut error = None;
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "code" => code = Some(value.into_owned()),
            "state" => state = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            _ => {}
        }
    }

    if let Some(error) = error {
        // `access_denied` when the user cancels; log only the error code Google sent.
        tracing::info!(error, "Google returned an error instead of a code");
        return Request::Redirect(Err(AuthError::Denied.into()));
    }
    let Some(code) = code else {
        return Request::Other;
    };
    if state.map(CsrfToken::new).as_ref() != Some(expected) {
        tracing::warn!("sign-in redirect had the wrong state, so its code was not used");
        return Request::Redirect(Err(AuthError::StateMismatch.into()));
    }
    tracing::info!("sign-in redirect received");
    Request::Redirect(Ok(AuthorizationCode::new(code)))
}

async fn show_result(stream: &mut TcpStream, result: Result<(), &CoreError>) {
    let message = result.map_or_else(CoreError::user_message, |()| SIGNED_IN);
    respond(stream, "200 OK", &format!("{message} {CLOSE_TAB}")).await;
}

async fn respond(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Paperplane</title></head>\
         <body style=\"font-family: -apple-system, sans-serif; margin: 4em auto; max-width: 32em\">\
         <p>{message}</p></body></html>"
    );
    write_response(stream, &format!("HTTP/1.1 {status}"), &body).await;
}

async fn write_response(stream: &mut TcpStream, head: &str, body: &str) {
    let response = format!(
        "{head}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The browser may already be gone; the login's result stands either way.
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

fn listener_error(context: &str, e: &io::Error) -> CoreError {
    tracing::error!(error = %e, "{context}");
    CoreError::Network(format!("{context}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(5);

    fn state() -> CsrfToken {
        CsrfToken::new("expected-state".to_owned())
    }

    /// Sends one GET for `target` and returns the whole response.
    async fn get(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let request = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    /// Waits for the code, and tells the browser the sign-in worked.
    async fn wait(loopback: &Loopback, timeout: Duration) -> CoreResult<AuthorizationCode> {
        let (code, browser) = loopback.wait_for_code(&state(), timeout).await?;
        browser.show_result(Ok(())).await;
        Ok(code)
    }

    #[tokio::test]
    async fn binds_a_free_loopback_port() {
        let first = Loopback::bind().await.unwrap();
        let second = Loopback::bind().await.unwrap();
        assert_ne!(first.port(), 0);
        assert_ne!(first.port(), second.port());
        let addr = first.listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback());
    }

    #[tokio::test]
    async fn returns_the_code_for_a_matching_state() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let browser =
            tokio::spawn(async move { get(port, "/?state=expected-state&code=4%2Fabc").await });

        let code = wait(&loopback, LONG).await.unwrap();
        assert_eq!(code.secret(), "4/abc");

        let response = browser.await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.contains(SIGNED_IN), "{response}");
    }

    #[tokio::test]
    async fn a_wrong_state_ends_the_login_without_the_code() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let browser = tokio::spawn(async move { get(port, "/?state=forged&code=abc").await });

        let error = wait(&loopback, LONG).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::StateMismatch));
        let response = browser.await.unwrap();
        assert!(response.contains("could not be verified"), "{response}");
    }

    #[tokio::test]
    async fn a_missing_state_counts_as_wrong() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        tokio::spawn(async move { get(port, "/?code=abc").await });

        let error = wait(&loopback, LONG).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::StateMismatch));
    }

    #[tokio::test]
    async fn access_denied_means_the_user_cancelled() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let browser =
            tokio::spawn(
                async move { get(port, "/?error=access_denied&state=expected-state").await },
            );

        let error = wait(&loopback, LONG).await.unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::Denied));
        let response = browser.await.unwrap();
        assert!(response.contains("Sign-in was cancelled."), "{response}");
    }

    #[tokio::test]
    async fn other_paths_get_a_404_and_the_wait_goes_on() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let browser = tokio::spawn(async move {
            let favicon = get(port, "/favicon.ico").await;
            let bare = get(port, "/").await;
            let redirect = get(port, "/?state=expected-state&code=abc").await;
            (favicon, bare, redirect)
        });

        let code = wait(&loopback, LONG).await.unwrap();
        assert_eq!(code.secret(), "abc");
        let (favicon, bare, redirect) = browser.await.unwrap();
        assert!(favicon.starts_with("HTTP/1.1 404"), "{favicon}");
        assert!(bare.starts_with("HTTP/1.1 404"), "{bare}");
        assert!(redirect.starts_with("HTTP/1.1 200"), "{redirect}");
    }

    #[tokio::test]
    async fn an_idle_connection_does_not_block_the_redirect() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let browser = tokio::spawn(async move {
            // A spare connection that never sends anything, as browsers open.
            let _idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .unwrap();
            get(port, "/?state=expected-state&code=abc").await
        });

        let code = wait(&loopback, LONG).await.unwrap();
        assert_eq!(code.secret(), "abc");
        browser.await.unwrap();
    }

    #[tokio::test]
    async fn a_redirect_finishing_after_a_404_is_still_seen() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        let browser = tokio::spawn(async move {
            // Accepted first, but sends its request only after the favicon is answered,
            // so no further accept wakes the loop.
            let mut redirect = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .unwrap();
            get(port, "/favicon.ico").await;
            let request = "GET /?state=expected-state&code=abc HTTP/1.1\r\n\r\n";
            redirect.write_all(request.as_bytes()).await.unwrap();
            let mut response = String::new();
            redirect.read_to_string(&mut response).await.unwrap();
            response
        });

        let code = wait(&loopback, LONG).await.unwrap();
        assert_eq!(code.secret(), "abc");
        assert!(browser.await.unwrap().starts_with("HTTP/1.1 200"));
    }

    #[tokio::test]
    async fn gives_up_after_the_timeout() {
        let loopback = Loopback::bind().await.unwrap();
        let error = wait(&loopback, Duration::from_millis(50))
            .await
            .unwrap_err();
        assert_eq!(error, CoreError::Auth(AuthError::TimedOut));
    }

    #[tokio::test]
    async fn dropping_the_loopback_releases_the_port() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.port();
        drop(loopback);
        assert!(
            TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .is_err()
        );
    }
}
