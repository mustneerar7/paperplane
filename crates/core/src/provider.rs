//! The traits each mail provider implements, so new providers fit without core changes.
//!
//! Gmail implements both in its own crate, and core only sees the traits. In M0 they are
//! empty placeholders; their methods arrive with the types they need.
//!
//! The methods will use native `async fn` with `Send` bounds spelled out where `dyn` is
//! needed. If object safety gets in the way, providers are stored in an enum keyed by
//! `ProviderKind` instead. `Core` will get a registry mapping `ProviderKind` to each one.

/// Signs a user in to a provider and keeps their access fresh.
///
/// Methods arriving in M1:
/// - `kind()` names the provider.
/// - `begin_login()` returns the URL to open and a pending `LoginSession`.
/// - `LoginSession::finish()` waits for the redirect, exchanges the code and returns a
///   `LoginOutcome` with the email, display name, scopes and refresh token.
/// - `access_token(account, refresh_token)` returns a fresh access token.
/// - `revoke(refresh_token)` signs out at the provider.
pub trait AuthProvider: Send + Sync {}

/// Reads mail from a provider.
///
/// Methods arriving in M2:
/// - `list_labels(account)` lists labels.
/// - `full_sync(account, sink)` downloads everything and returns the `SyncState`.
/// - `incremental_sync(account, state, sink)` applies changes since the cursor.
/// - `fetch_body(account, message_id)` downloads one message body.
pub trait MailProvider: Send + Sync {}
