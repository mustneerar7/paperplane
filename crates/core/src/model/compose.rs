//! What the compose window works with: email addresses, drafts and the contacts that
//! autocomplete suggests.

use std::collections::HashSet;
use std::fmt;

use super::{
    AccountId, DraftAttachment, MAX_ATTACHMENTS_SIZE, RichDoc, SignatureId, SystemLabel, Timestamp,
};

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
        let (mut found, rest) = Self::split_typed(text);
        found.extend(Self::parse(rest));
        found
    }

    /// The mailboxes that a separator already ends, and the text still being typed after the
    /// last one.
    pub fn split_typed(text: &str) -> (Vec<Self>, &str) {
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
        (found, &text[start..])
    }

    /// Keeps only the first copy of each mailbox across these lists, in this order.
    pub fn drop_repeats<'a>(lists: impl IntoIterator<Item = &'a mut Vec<Self>>) {
        let mut seen = HashSet::new();
        for list in lists {
            list.retain(|address| seen.insert(address.key()));
        }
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
    /// The signature last put into the body, whose blocks are tagged there.
    pub signature: Option<SignatureId>,
    /// Set for a reply or forward.
    pub reply: Option<ReplyContext>,
    /// In the order they were added. Stored apart from the rest, so saving a draft does not
    /// change them.
    pub attachments: Vec<DraftAttachment>,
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
            signature: None,
            reply: None,
            attachments: Vec::new(),
        }
    }

    /// Whether the message may be sent as it is.
    pub fn send_check(&self) -> SendCheck {
        let mut recipients = self.to.iter().chain(&self.cc).chain(&self.bcc).peekable();
        if recipients.peek().is_none() {
            SendCheck::NoRecipients
        } else if !recipients.all(Address::is_valid) {
            SendCheck::InvalidAddress
        } else if self.attachments_size() > MAX_ATTACHMENTS_SIZE {
            SendCheck::TooLarge
        } else if self.subject.trim().is_empty() {
            SendCheck::NoSubject
        } else {
            SendCheck::Ready
        }
    }

    /// The size of all files together, in bytes before encoding.
    pub fn attachments_size(&self) -> u64 {
        let sizes = self.attachments.iter().map(|a| a.file.size);
        sizes.map(|size| u64::try_from(size).unwrap_or(0)).sum()
    }

    /// Nothing typed yet, so closing such a draft keeps nothing. A signature is there without
    /// any typing.
    pub fn is_empty(&self) -> bool {
        self.to.is_empty()
            && self.cc.is_empty()
            && self.bcc.is_empty()
            && self.subject.trim().is_empty()
            && self.body.is_unwritten()
            && self.attachments.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendCheck {
    Ready,
    NoRecipients,
    InvalidAddress,
    /// The files are over [`MAX_ATTACHMENTS_SIZE`].
    TooLarge,
    /// Can be sent once the user confirms that they meant to leave the subject out.
    NoSubject,
}

/// What a reply or forward needs from the message it answers. The ids are Message-ID values,
/// angle brackets included, as they go into the In-Reply-To and References headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyContext {
    /// The thread to join. `None` for a forward, which starts one of its own.
    pub thread_remote_id: Option<String>,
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

impl ContactUse {
    /// Who a message says the user has mail with: the people the user sent it to, or else its
    /// sender. `labels` are the provider's ids. Drafts count for no one, since nothing was
    /// sent yet.
    pub fn of_message<L: AsRef<str>>(
        from: &str,
        to: &str,
        cc: &str,
        at: Timestamp,
        labels: &[L],
    ) -> Vec<Self> {
        let has = |label: SystemLabel| labels.iter().any(|id| id.as_ref() == label.remote_id());
        if has(SystemLabel::Draft) {
            return Vec::new();
        }
        let sent = has(SystemLabel::Sent);
        let addresses = if sent {
            let mut addresses = Address::parse_list(to);
            addresses.extend(Address::parse_list(cc));
            addresses
        } else {
            Address::parse_list(from)
        };
        addresses
            .into_iter()
            .filter(Address::is_valid)
            .map(|address| Self { address, sent, at })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Attachment, DraftAttachmentId};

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
    fn typed_text_gives_up_only_the_mailboxes_a_separator_ends() {
        let typed = r#""Ruiz, Ana" <ana@example.com>, bo@exa"#;
        assert_eq!(
            Address::split_typed(typed),
            (vec![named("Ruiz, Ana", "ana@example.com")], " bo@exa")
        );
        assert_eq!(Address::split_typed(r#""Ruiz, A"#), (vec![], r#""Ruiz, A"#));
    }

    #[test]
    fn only_the_first_copy_of_an_address_is_kept() {
        let mut to = Address::parse_list("ana@example.com, bo@example.com, Ana@Example.com");
        let mut cc = Address::parse_list("Bo <BO@example.com>, cy@example.com");
        let mut bcc = Address::parse_list("CY@example.com, ana@example.com, dee@example.com");
        Address::drop_repeats([&mut to, &mut cc, &mut bcc]);
        assert_eq!(to, [bare("ana@example.com"), bare("bo@example.com")]);
        assert_eq!(cc, [bare("cy@example.com")]);
        assert_eq!(bcc, [bare("dee@example.com")]);
    }

    #[test]
    fn sending_needs_recipients_that_are_all_valid() {
        let mut draft = Draft::new(AccountId::new(1));
        assert_eq!(draft.send_check(), SendCheck::NoRecipients);
        draft.bcc.push(bare("bo@example.com"));
        assert_eq!(draft.send_check(), SendCheck::NoSubject);
        draft.subject = "Hi".to_owned();
        assert_eq!(draft.send_check(), SendCheck::Ready);
        draft.cc.push(bare("ana"));
        assert_eq!(draft.send_check(), SendCheck::InvalidAddress);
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
            "a na@example.com",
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
        draft
            .body
            .set_signature(Some(&RichDoc::from_plain_text("Sam")));
        assert!(draft.is_empty());
        draft.bcc.push(bare("bo@example.com"));
        assert!(!draft.is_empty());
    }

    fn file(size: u64) -> DraftAttachment {
        DraftAttachment {
            id: DraftAttachmentId::new(1),
            file: Attachment {
                name: "report.pdf".to_owned(),
                mime_type: "application/pdf".to_owned(),
                size: i64::try_from(size).unwrap(),
            },
        }
    }

    #[test]
    fn a_draft_with_only_a_file_is_not_empty() {
        let mut draft = Draft::new(AccountId::new(1));
        draft.attachments.push(file(0));
        assert!(!draft.is_empty());
    }

    #[test]
    fn files_over_the_limit_cannot_be_sent_even_without_a_subject() {
        let mut draft = Draft::new(AccountId::new(1));
        draft.to.push(bare("bo@example.com"));
        draft.attachments = vec![file(MAX_ATTACHMENTS_SIZE - 1), file(1)];
        assert_eq!(draft.send_check(), SendCheck::NoSubject);
        draft.attachments.push(file(1));
        assert_eq!(draft.send_check(), SendCheck::TooLarge);
    }
}
