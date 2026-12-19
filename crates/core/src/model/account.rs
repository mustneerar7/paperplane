use std::fmt;
use std::sync::Arc;

use super::Timestamp;

/// The database id of a signed-in account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(i64);

impl AccountId {
    pub const fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// Which mail service an account belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Gmail,
}

/// Whether an account can be used right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountStatus {
    Active,
    /// The provider rejected the stored grant, so the user must sign in again.
    NeedsReauth,
    Disabled,
}

/// A profile picture, in whatever image format the provider served.
#[derive(Clone, PartialEq, Eq)]
pub struct Avatar(Arc<[u8]>);

impl Avatar {
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self(bytes.into())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

// Image bytes would flood any log line that prints an account.
impl fmt::Debug for Avatar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Avatar({} bytes)", self.0.len())
    }
}

/// A stored account. Its tokens live in the secret store, never here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: AccountId,
    pub provider: ProviderKind,
    pub email: String,
    pub display_name: Option<String>,
    pub avatar: Option<Avatar>,
    pub scopes: Vec<String>,
    pub status: AccountStatus,
    pub created_at: Timestamp,
}

/// An account to insert; the repository assigns the id and times.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount {
    pub provider: ProviderKind,
    pub email: String,
    pub display_name: Option<String>,
    pub avatar: Option<Avatar>,
    pub scopes: Vec<String>,
    pub status: AccountStatus,
}
