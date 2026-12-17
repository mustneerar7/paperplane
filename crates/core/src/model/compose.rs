//! What the compose window works with: email addresses, drafts and the contacts that
//! autocomplete suggests.

use std::fmt;

use super::{AccountId, RichDoc, Timestamp};

/// One mailbox, such as `Ana Ruiz <ana@example.com>`. The address is kept as typed, valid or
/// not, so a draft can hold a half-typed recipient until the user fixes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    pub name: Option<String>,
    pub email: String,
}

impl Address {
    pub fn new(name: Option<&str>, email: &str) -> Self {
        Self {
            name: name
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned),
            email: email.trim().to_owned(),
        }
    }

    /// Reads one mailbox: `Name <email>`, `"Last, First" <email>` or a bare `email`.
    /// `None` for an empty string.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if let Some(open) = text.rfind('<')
            && text.ends_with('>')
        {
            let email = &text[open + 1..text.len() - 1];
            return Some(Self::new(Some(&unquote(&text[..open])), email));
        }
        Some(Self::new(None, text))
    }

    /// Reads a header such as To, where commas or semicolons separate mailboxes. Separators
    /// inside quotes or angle brackets belong to the mailbox.
    pub fn parse_list(text: &str) -> Vec<Self> {
        let mut found = Vec::new();
        let (mut start, mut quoted, mut bracketed, mut escaped) = (0, false, false, false);
        for (index, c) in text.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' if quoted => escaped = true,
                '"' => quoted = !quoted,
                '<' if !quoted => bracketed = true,
                '>' if !quoted => bracketed = false,
                ',' | ';' if !quoted && !bracketed => {
                    found.extend(Self::parse(&text[start..index]));
                    start = index + 1;
                }
                _ => {}
            }
        }
        found.extend(Self::parse(&text[start..]));
        found
    }

    pub fn format_list(addresses: &[Self]) -> String {
        addresses
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Whether this looks like an address mail can be sent to. A loose check, not RFC 5322:
    /// it catches typos, and the provider rejects the rest.
    pub fn is_valid(&self) -> bool {
        let Some((local, domain)) = self.email.rsplit_once('@') else {
            return false;
        };
        !local.is_empty()
            && !local.contains('@')
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !domain.contains("..")
            && !self
                .email
                .chars()
                .any(|c| c.is_whitespace() || "<>,;\"".contains(c))
    }

    /// The address in lowercase, for spotting the same mailbox written twice.
    pub fn key(&self) -> String {
        self.email.to_lowercase()
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.name {
            None => f.write_str(&self.email),
            Some(name) if name.chars().any(|c| "()<>[]:;@\\,.\"".contains(c)) => {
                let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
                write!(f, "\"{escaped}\" <{}>", self.email)
            }
            Some(name) => write!(f, "{name} <{}>", self.email),
        }
    }
}

fn unquote(name: &str) -> String {
    let name = name.trim();
    let Some(inner) = name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) else {
        return name.to_owned();
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DraftId(i64);

impl DraftId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// A message being written. The sender is the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub account: AccountId,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    pub body: RichDoc,
    /// Set for a reply or forward, so the sent message joins the original's thread.
    pub reply: Option<ReplyContext>,
}

impl Draft {
    pub fn new(account: AccountId) -> Self {
        Self {
            account,
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: String::new(),
            body: RichDoc::default(),
            reply: None,
        }
    }

    /// Nothing typed yet: closing such a draft keeps nothing.
    pub fn is_empty(&self) -> bool {
        self.to.is_empty()
            && self.cc.is_empty()
            && self.bcc.is_empty()
            && self.subject.trim().is_empty()
            && self.body.is_empty()
    }
}

/// What a reply needs from the message it answers. The ids are Message-ID values, angle
/// brackets included, as they go into the In-Reply-To and References headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyContext {
    pub thread_remote_id: String,
    pub in_reply_to: String,
    /// Oldest first.
    pub references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedDraft {
    pub id: DraftId,
    pub draft: Draft,
    pub updated_at: Timestamp,
}

/// Someone the user has mail with, for autocomplete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub address: Address,
    /// Messages they sent to the user, or that the user sent to them.
    pub use_count: i64,
    /// Messages the user sent to them, which rank them first.
    pub sent_count: i64,
    pub last_used_at: Timestamp,
}

/// One message to or from a contact, as sync and sending record it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactUse {
    pub address: Address,
    /// The user sent this message to them.
    pub sent: bool,
    pub at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, email: &str) -> Address {
        Address::new(Some(name), email)
    }

    fn bare(email: &str) -> Address {
        Address::new(None, email)
    }

    #[test]
    fn parses_names_brackets_and_bare_addresses() {
        assert_eq!(
            Address::parse("Ana Ruiz <ana@example.com>"),
            Some(named("Ana Ruiz", "ana@example.com"))
        );
        assert_eq!(
            Address::parse(" <ana@example.com> "),
            Some(bare("ana@example.com"))
        );
        assert_eq!(
            Address::parse("bo@example.com"),
            Some(bare("bo@example.com"))
        );
        assert_eq!(Address::parse("   "), None);
    }

    #[test]
    fn a_list_splits_only_between_mailboxes() {
        let list = Address::parse_list(
            r#""Ruiz, Ana" <ana@example.com>; bo@example.com,, "Lee \"LP\" Park" <lee@example.com>"#,
        );
        assert_eq!(
            list,
            [
                named("Ruiz, Ana", "ana@example.com"),
                bare("bo@example.com"),
                named("Lee \"LP\" Park", "lee@example.com"),
            ]
        );
    }

    #[test]
    fn formatting_quotes_names_that_need_it_and_reads_back_the_same() {
        let list = vec![
            named("Ruiz, Ana", "ana@example.com"),
            named("Bo Chen", "bo@example.com"),
            named("Lee \"LP\" Park", "lee@example.com"),
            bare("half@typed"),
        ];
        let text = Address::format_list(&list);
        assert_eq!(
            text,
            r#""Ruiz, Ana" <ana@example.com>, Bo Chen <bo@example.com>, "Lee \"LP\" Park" <lee@example.com>, half@typed"#
        );
        assert_eq!(Address::parse_list(&text), list);
    }

    #[test]
    fn validity_catches_typos() {
        for good in ["ana@example.com", "a.b+tag@mail.example.co.uk"] {
            assert!(bare(good).is_valid(), "{good}");
        }
        for bad in [
            "ana",
            "ana@",
            "@example.com",
            "ana@example",
            "ana@@example.com",
            "a na@x.com",
            "ana@x..com",
        ] {
            assert!(!bare(bad).is_valid(), "{bad}");
        }
    }

    #[test]
    fn a_new_draft_is_empty_until_something_is_typed() {
        let mut draft = Draft::new(AccountId::new(1));
        assert!(draft.is_empty());
        draft.subject = "  ".to_owned();
        assert!(draft.is_empty());
        draft.bcc.push(bare("bo@example.com"));
        assert!(!draft.is_empty());
    }
}
