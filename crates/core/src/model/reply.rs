//! What a reply or forward starts with: its recipients, subject, quote and threading.

use super::{
    AccountId, Address, Block, BlockKind, BlockRole, Draft, MessageAttachment, MessageHeader,
    ReplyContext, ReplyHeaders, RichDoc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReplyKind {
    Reply,
    ReplyAll,
    Forward,
}

/// A reply or forward that is ready to be written. It is not stored yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub draft: Draft,
    /// To put on the draft once it is stored.
    pub carried: CarriedFiles,
}

/// The files that go along with a forwarded message. A reply has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedFiles {
    /// The account that has the message.
    pub account: AccountId,
    /// The message's id at the provider.
    pub message: String,
    pub files: Vec<MessageAttachment>,
}

impl CarriedFiles {
    /// In bytes, before encoding.
    pub fn size(&self) -> u64 {
        let sizes = self.files.iter().map(|f| f.file.size);
        sizes.map(|size| u64::try_from(size).unwrap_or(0)).sum()
    }
}

/// The message a reply or forward is about.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Original<'a> {
    pub(crate) account: AccountId,
    /// The account's own address, which a reply must not go to.
    pub(crate) own_email: &'a str,
    pub(crate) thread_remote_id: &'a str,
    pub(crate) message: &'a MessageHeader,
    pub(crate) headers: &'a ReplyHeaders,
    pub(crate) text: &'a str,
    /// When it was sent, as the quote shows it.
    pub(crate) date: &'a str,
}

impl Draft {
    pub(crate) fn answering(kind: ReplyKind, original: &Original) -> Self {
        let (to, cc) = recipients(kind, original);
        Self {
            to,
            cc,
            subject: subject(kind, &original.message.subject),
            body: quote(kind, original),
            reply: Some(threading(kind, original)),
            ..Self::new(original.account)
        }
    }
}

fn recipients(kind: ReplyKind, original: &Original) -> (Vec<Address>, Vec<Address>) {
    // Leaves out names that stand for no address, such as `undisclosed-recipients:;`.
    let read = |header: &str| {
        let mut addresses = Address::parse_list(header);
        addresses.retain(Address::is_valid);
        addresses
    };
    let is_own = |address: &Address| address.key() == original.own_email.to_lowercase();

    let from = read(&original.message.from_addr);
    let reply_to = read(&original.headers.reply_to);
    let original_to = read(&original.message.to_addrs);
    let is_sent = from.iter().any(is_own);
    let sender = if reply_to.is_empty() {
        from.clone()
    } else {
        reply_to
    };

    let (mut to, mut cc) = match kind {
        ReplyKind::Forward => return (Vec::new(), Vec::new()),
        // Carries on writing to the same people.
        ReplyKind::Reply if is_sent => (original_to, Vec::new()),
        ReplyKind::ReplyAll if is_sent => (original_to, read(&original.headers.cc_addrs)),
        ReplyKind::Reply => (sender, Vec::new()),
        ReplyKind::ReplyAll => (
            sender.into_iter().chain(original_to).collect(),
            read(&original.headers.cc_addrs),
        ),
    };
    Address::drop_repeats([&mut to, &mut cc]);
    for list in [&mut to, &mut cc] {
        list.retain(|address| !is_own(address));
    }
    if to.is_empty() && cc.is_empty() {
        // Mail the user sent to themselves, or whose Reply-To is the user.
        to = from;
    }
    (to, cc)
}

fn subject(kind: ReplyKind, original: &str) -> String {
    let original = original.trim();
    let (prefix, known): (_, &[&str]) = match kind {
        ReplyKind::Reply | ReplyKind::ReplyAll => ("Re:", &["re:"]),
        // Outlook writes FW.
        ReplyKind::Forward => ("Fwd:", &["fwd:", "fw:"]),
    };
    let has_prefix = known.iter().any(|known| {
        original
            .get(..known.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(known))
    });
    if has_prefix {
        original.to_owned()
    } else {
        format!("{prefix} {original}").trim_end().to_owned()
    }
}

fn threading(kind: ReplyKind, original: &Original) -> ReplyContext {
    let message_id = original.headers.message_id.trim().to_owned();
    let mut references: Vec<String> = original
        .headers
        .references
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if !message_id.is_empty() && references.last() != Some(&message_id) {
        references.push(message_id.clone());
    }
    ReplyContext {
        thread_remote_id: (kind != ReplyKind::Forward)
            .then(|| original.thread_remote_id.to_owned()),
        in_reply_to: message_id,
        references,
    }
}

/// A line to write on, then a blank line and the original. The signature goes in between.
fn quote(kind: ReplyKind, original: &Original) -> RichDoc {
    let message = original.message;
    let introduction = match kind {
        ReplyKind::Reply | ReplyKind::ReplyAll => {
            let from = Address::parse(&message.from_addr);
            let name = from.map_or_else(String::new, |from| from.name.unwrap_or(from.email));
            vec![format!("On {}, {name} wrote:", original.date)]
        }
        ReplyKind::Forward => vec![
            "---------- Forwarded message ----------".to_owned(),
            format!("From: {}", message.from_addr),
            format!("Date: {}", original.date),
            format!("Subject: {}", message.subject),
            format!("To: {}", message.to_addrs),
        ],
    };
    let introduction = introduction.iter().map(|line| Block::paragraph(line));
    let quoted = original.text.lines().map(|line| Block {
        kind: BlockKind::Quote,
        ..Block::paragraph(line.trim_end())
    });
    let original = [Block::empty()]
        .into_iter()
        .chain(introduction)
        .chain(quoted);
    let original = original.map(|block| Block {
        role: BlockRole::Quoted,
        ..block
    });
    RichDoc {
        blocks: [Block::empty()].into_iter().chain(original).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MessageId, RunStyle, Timestamp};

    const OWN: &str = "ada@example.com";

    fn message(from: &str, to: &str, subject: &str) -> MessageHeader {
        MessageHeader {
            id: MessageId::new(1),
            remote_id: "m1".to_owned(),
            from_addr: from.to_owned(),
            to_addrs: to.to_owned(),
            subject: subject.to_owned(),
            date: Timestamp::from_millis(0),
            snippet: String::new(),
            size: 1,
            has_body: true,
            reply_headers: None,
        }
    }

    fn answer(kind: ReplyKind, message: &MessageHeader, headers: &ReplyHeaders) -> Draft {
        let original = Original {
            account: AccountId::new(1),
            own_email: OWN,
            thread_remote_id: "t1",
            message,
            headers,
            text: "Are you in?\n\nBo",
            date: "19 Dec 2026, 14:05",
        };
        Draft::answering(kind, &original)
    }

    fn emails(addresses: &[Address]) -> Vec<&str> {
        addresses.iter().map(|a| a.email.as_str()).collect()
    }

    /// Who a message from `from`, with these headers, is answered to: To and Cc.
    fn answered(kind: ReplyKind, from: &str, to: &str, cc: &str, reply_to: &str) -> [String; 2] {
        let headers = ReplyHeaders {
            cc_addrs: cc.to_owned(),
            reply_to: reply_to.to_owned(),
            ..ReplyHeaders::default()
        };
        let draft = answer(kind, &message(from, to, "Lunch"), &headers);
        assert!(draft.bcc.is_empty());
        [draft.to, draft.cc].map(|list| emails(&list).join(" "))
    }

    const TO: &str = "Ada <ADA@example.com>, Cy <cy@example.com>";
    const CC: &str = "dee@example.com, bo@example.com, ada@example.com";

    #[test]
    fn reply_goes_to_the_sender_only() {
        let to = answered(ReplyKind::Reply, "Bo <bo@example.com>", TO, CC, "");
        assert_eq!(to, ["bo@example.com", ""]);
    }

    #[test]
    fn reply_to_replaces_the_sender() {
        let list = "team@example.com";
        let to = answered(ReplyKind::Reply, "bo@example.com", TO, CC, list);
        assert_eq!(to, [list, ""]);
    }

    #[test]
    fn reply_all_leaves_out_the_user_and_repeats() {
        let to = answered(ReplyKind::ReplyAll, "bo@example.com", TO, CC, "");
        assert_eq!(to, ["bo@example.com cy@example.com", "dee@example.com"]);
    }

    #[test]
    fn answering_ones_own_message_writes_to_the_same_people() {
        let to = answered(ReplyKind::Reply, "Ada <ada@example.com>", TO, CC, "");
        assert_eq!(to, ["cy@example.com", ""]);
        let to = answered(ReplyKind::ReplyAll, OWN, TO, CC, "");
        assert_eq!(to, ["cy@example.com", "dee@example.com bo@example.com"]);
    }

    #[test]
    fn there_is_always_someone_to_answer() {
        assert_eq!(answered(ReplyKind::ReplyAll, OWN, OWN, "", ""), [OWN, ""]);
        let to = answered(ReplyKind::Reply, "bo@example.com", TO, "", OWN);
        assert_eq!(to, ["bo@example.com", ""]);
    }

    #[test]
    fn names_without_an_address_are_left_out() {
        let hidden = "undisclosed-recipients:;";
        let to = answered(ReplyKind::ReplyAll, "bo@example.com", hidden, "", "");
        assert_eq!(to, ["bo@example.com", ""]);
    }

    #[test]
    fn a_forward_starts_without_recipients() {
        let to = answered(ReplyKind::Forward, "bo@example.com", TO, CC, "");
        assert_eq!(to, ["", ""]);
    }

    #[test]
    fn a_subject_gets_each_prefix_once() {
        for (kind, original, expected) in [
            (ReplyKind::Reply, "Lunch", "Re: Lunch"),
            (ReplyKind::ReplyAll, "RE: Lunch", "RE: Lunch"),
            (ReplyKind::Reply, "Report", "Re: Report"),
            (ReplyKind::Reply, "Fwd: Lunch", "Re: Fwd: Lunch"),
            (ReplyKind::Reply, "é", "Re: é"),
            (ReplyKind::Reply, "", "Re:"),
            (ReplyKind::Forward, "Re: Lunch", "Fwd: Re: Lunch"),
            (ReplyKind::Forward, "fwd: Lunch", "fwd: Lunch"),
            (ReplyKind::Forward, "FW: Lunch", "FW: Lunch"),
        ] {
            assert_eq!(subject(kind, original), expected);
        }
    }

    #[test]
    fn threading_follows_the_original() {
        let message = message("bo@example.com", OWN, "Lunch");
        let headers = ReplyHeaders {
            message_id: "<two@example.com>".to_owned(),
            references: "<zero@example.com>\r\n <one@example.com>".to_owned(),
            ..ReplyHeaders::default()
        };
        let reply = answer(ReplyKind::Reply, &message, &headers).reply.unwrap();
        assert_eq!(reply.thread_remote_id.as_deref(), Some("t1"));
        assert_eq!(reply.in_reply_to, "<two@example.com>");
        assert_eq!(
            reply.references,
            [
                "<zero@example.com>",
                "<one@example.com>",
                "<two@example.com>"
            ]
        );

        let forward = answer(ReplyKind::Forward, &message, &headers);
        assert_eq!(forward.reply.unwrap().thread_remote_id, None);

        let unknown = answer(ReplyKind::Reply, &message, &ReplyHeaders::default());
        assert!(unknown.reply.unwrap().references.is_empty());
    }

    #[test]
    fn the_signature_and_the_original_follow_what_is_written() {
        let message = message("Bo Li <bo@example.com>", OWN, "Lunch");
        let signature = RichDoc::from_plain_text("Ada");
        let written = |kind| {
            let mut body = answer(kind, &message, &ReplyHeaders::default()).body;
            assert!(body.is_unwritten());
            body.set_signature(Some(&signature));
            body.replace(0..0, "Yes.", &RunStyle::default());
            // The files have no spaces at the ends of lines, as editors trim them.
            let text = body.to_flowed_text().replace(" \n", "\n");
            (body.to_html(), text)
        };
        let (html, text) = written(ReplyKind::Reply);
        assert_eq!(html, include_str!("../../tests/fixtures/reply.html"));
        assert_eq!(text, include_str!("../../tests/fixtures/reply.txt"));
        let (html, text) = written(ReplyKind::Forward);
        assert_eq!(html, include_str!("../../tests/fixtures/forward.html"));
        assert_eq!(text, include_str!("../../tests/fixtures/forward.txt"));
    }
}
