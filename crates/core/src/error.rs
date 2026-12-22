//! The core error type returned by every public function.
//!
//! Adapters turn their own errors into [`CoreError`] at the boundary, carrying details as
//! strings so core never depends on diesel, reqwest or keyring. Whoever creates an error
//! logs the full detail with `tracing` at that point.

use thiserror::Error;

use crate::model::ProviderKind;

pub type CoreResult<T> = Result<T, CoreError>;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CoreError {
    #[error("storage error: {0}")]
    Storage(String),

    #[error("secret store error: {0}")]
    Secrets(String),

    #[error("authentication error: {0}")]
    Auth(#[from] AuthError),

    #[error("network error: {0}")]
    Network(String),

    /// The provider got the request and said no, so repeating it as it is cannot help.
    #[error("refused: {0}")]
    Refused(String),

    /// The connection broke off after a message went out, so it may or may not be sent.
    #[error("sending was not confirmed: {0}")]
    SendUnconfirmed(String),

    /// A file the user picked is missing, not a regular file or not readable. Leaves out its
    /// path, which is only logged.
    #[error("could not read a file: {0}")]
    FileUnreadable(String),

    /// The files on a draft would be over `MAX_ATTACHMENTS_SIZE`.
    #[error("the attachments are too large")]
    TooLarge,

    /// The stored copy of a file on a draft is gone, so the draft cannot be sent whole.
    #[error("an attached file is missing")]
    AttachmentMissing,

    /// A received file could not be written, for example because the disk is full.
    #[error("could not save a file: {0}")]
    FileNotSaved(String),

    #[error("not found: {0}")]
    NotFound(&'static str),

    /// Something with the same name is already there, such as a label.
    #[error("already exists: {0}")]
    AlreadyExists(String),

    #[error("{0:?} sign-in is not set up")]
    ProviderNotConfigured(ProviderKind),

    /// An update is not signed by us, or is not the file that was signed for.
    #[error("update rejected: {0}")]
    UpdateRejected(String),

    #[error("cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AuthError {
    #[error("sign-in was denied")]
    Denied,

    #[error("OAuth state mismatch")]
    StateMismatch,

    #[error("no refresh token returned")]
    NoRefreshToken,

    #[error("required scope not granted")]
    MissingScope,

    #[error("sign-in expired")]
    Expired,

    #[error("sign-in timed out")]
    TimedOut,

    #[error("sign-in request rejected")]
    Rejected,

    #[error("account cannot be used")]
    UnsupportedAccount,
}

impl CoreError {
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Storage(_) => "Paperplane could not read or save its local data.",
            Self::Secrets(_) => "Paperplane could not access the Keychain.",
            Self::Auth(e) => e.user_message(),
            Self::Network(_) => "Paperplane could not reach the server.",
            Self::Refused(_) => "The mail server did not accept this.",
            Self::SendUnconfirmed(_) => {
                "The connection was lost, so this may already be sent. Check Sent before you retry."
            }
            Self::FileUnreadable(_) => {
                "Paperplane could not read this file. Folders and apps cannot be attached."
            }
            Self::TooLarge => "The files on one message can be up to 25 MB together.",
            Self::AttachmentMissing => {
                "An attached file is missing. Remove it and attach it again."
            }
            Self::FileNotSaved(_) => {
                "The file could not be saved. The disk may be full, or the folder may not allow it."
            }
            Self::NotFound(_) => "The item you asked for no longer exists.",
            Self::AlreadyExists(_) => "That name is already taken.",
            Self::ProviderNotConfigured(_) => "Sign-in for this mail provider is not set up yet.",
            Self::UpdateRejected(_) => {
                "This update could not be verified, so it was not installed."
            }
            Self::Cancelled => "The operation was cancelled.",
        }
    }
}

impl AuthError {
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Denied => "Sign-in was cancelled.",
            Self::StateMismatch => "Sign-in could not be verified, so please try again.",
            Self::NoRefreshToken => "Sign-in did not complete, so please try again.",
            Self::MissingScope => {
                "Paperplane needs permission to read and change your mail. Sign in again and allow access to Gmail."
            }
            Self::Expired => "Your sign-in has expired, so please sign in again.",
            Self::TimedOut => "Sign-in took too long, so please try again.",
            Self::Rejected => "The mail provider rejected Paperplane's sign-in request.",
            Self::UnsupportedAccount => "This account can't be used with Paperplane.",
        }
    }
}
