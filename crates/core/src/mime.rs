//! Turns a draft into the bytes of the message to send.

use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address as Mailbox;
use mail_builder::headers::content_type::ContentType;
use mail_builder::headers::message_id::MessageId;
use mail_builder::mime::{MimePart, make_boundary};

use crate::model::{Account, Address, Draft, Timestamp};

/// A whole RFC 5322 message with a new Message-ID. It has a Bcc header, which the provider
/// must remove before delivery.
pub(crate) fn build(draft: &Draft, sender: &Account, at: Timestamp) -> Vec<u8> {
    let plain = ContentType::new("text/plain")
        .attribute("charset", "utf-8")
        .attribute("format", "flowed");
    let body = MimePart::new(
        "multipart/alternative",
        // The last part is the one readers prefer.
        vec![
            MimePart::new(plain, draft.body.to_flowed_text()),
            MimePart::new("text/html", draft.body.to_html()),
        ],
    );
    let from = Address::new(sender.display_name.as_deref(), &sender.email);
    let domain = sender.email.rsplit_once('@').map_or("localhost", |p| p.1);
    let mut message = MessageBuilder::new()
        .message_id(format!("{}@{domain}", make_boundary(".")))
        .date(at.as_millis() / 1000)
        .from(mailbox(&from))
        .subject(draft.subject.trim())
        .body(body);
    for (header, addresses) in [("To", &draft.to), ("Cc", &draft.cc), ("Bcc", &draft.bcc)] {
        if !addresses.is_empty() {
            let mailboxes = addresses.iter().map(mailbox).collect();
            message = message.header(header, Mailbox::new_list(mailboxes));
        }
    }
    if let Some(reply) = &draft.reply {
        let answered = message_ids(std::slice::from_ref(&reply.in_reply_to));
        let references = message_ids(&reply.references);
        for (header, ids) in [("In-Reply-To", answered), ("References", references)] {
            if !ids.is_empty() {
                message = message.header(header, MessageId::from(ids));
            }
        }
    }
    let mut raw = Vec::new();
    message.serialize(&mut raw);
    raw
}

fn mailbox(address: &Address) -> Mailbox<'_> {
    Mailbox::new_address(address.name.as_deref(), address.email.as_str())
}

/// The ids without their angle brackets, which the builder adds back. They come from someone
/// else's message and the builder writes them as they are, so whatever could end the header
/// early is dropped.
fn message_ids(ids: &[String]) -> Vec<String> {
    ids.iter()
        .map(|id| {
            id.chars()
                .filter(|c| !c.is_whitespace() && !c.is_control() && !"<>".contains(*c))
                .collect::<String>()
        })
        .filter(|id| !id.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use mail_parser::{AddressList, Message, MessageParser, TextList};

    use super::*;
    use crate::model::{AccountId, AccountStatus, ProviderKind, ReplyContext, RichDoc};

    fn sender(name: Option<&str>) -> Account {
        Account {
            id: AccountId::new(1),
            provider: ProviderKind::Gmail,
            email: "ada@example.com".to_owned(),
            display_name: name.map(str::to_owned),
            avatar: None,
            scopes: Vec::new(),
            status: AccountStatus::Active,
            created_at: Timestamp::from_millis(0),
        }
    }

    fn draft() -> Draft {
        Draft {
            to: vec![Address::new(Some("Bo Li"), "bo@example.com")],
            subject: "Lunch".to_owned(),
            ..Draft::new(AccountId::new(1))
        }
    }

    fn raw(draft: &Draft) -> Vec<u8> {
        build(
            draft,
            &sender(Some("Ada")),
            Timestamp::from_millis(86_400_000),
        )
    }

    fn parse(raw: &[u8]) -> Message<'_> {
        MessageParser::default().parse(raw).unwrap()
    }

    fn mailboxes(addresses: Option<AddressList<'_>>) -> Vec<(Option<String>, String)> {
        addresses
            .into_iter()
            .flat_map(|list| list.mailboxes())
            .map(|a| {
                let name = a.name().map(str::to_owned);
                (name, a.address().unwrap().to_owned())
            })
            .collect()
    }

    fn pair(name: &str, email: &str) -> (Option<String>, String) {
        (Some(name.to_owned()), email.to_owned())
    }

    #[test]
    fn headers_read_back_unchanged() {
        let long = "Résumé – 日本語の件名 🎉 ".repeat(8);
        let draft = Draft {
            to: vec![
                Address::new(Some("Zoë Müller-Lüdenscheidt"), "zoe@example.com"),
                Address::new(Some("Li, \"Bo\" (work)"), "bo@example.com"),
            ],
            cc: vec![Address::new(None, "cy@example.com")],
            bcc: vec![Address::new(Some("山田太郎"), "dee@example.com")],
            subject: long.clone(),
            ..draft()
        };
        let raw = raw(&draft);
        assert!(raw.is_ascii());
        let message = parse(&raw);
        assert_eq!(mailboxes(message.from()), [pair("Ada", "ada@example.com")]);
        assert_eq!(
            mailboxes(message.to()),
            [
                pair("Zoë Müller-Lüdenscheidt", "zoe@example.com"),
                pair("Li, \"Bo\" (work)", "bo@example.com"),
            ]
        );
        assert_eq!(
            mailboxes(message.cc()),
            [(None, "cy@example.com".to_owned())]
        );
        assert_eq!(
            mailboxes(message.bcc()),
            [pair("山田太郎", "dee@example.com")]
        );
        assert_eq!(message.subject(), Some(long.trim()));
        assert_eq!(message.date().unwrap().to_timestamp(), 86_400);
    }

    #[test]
    fn empty_headers_are_left_out() {
        let raw = build(&draft(), &sender(None), Timestamp::from_millis(0));
        let message = parse(&raw);
        assert_eq!(
            mailboxes(message.from()),
            [(None, "ada@example.com".to_owned())]
        );
        assert!(message.cc().is_none() && message.bcc().is_none());
        assert!(message.in_reply_to().is_none() && message.references().is_none());
    }

    #[test]
    fn every_message_gets_its_own_id_at_the_senders_domain() {
        let (first, second) = (raw(&draft()), raw(&draft()));
        let (first, second) = (parse(&first), parse(&second));
        let id = first.message_id().unwrap();
        assert!(id.ends_with("@example.com"), "{id}");
        assert_ne!(Some(id), second.message_id());
    }

    #[test]
    fn the_plain_part_comes_first_and_keeps_the_spaces_that_join_its_lines() {
        let text = "Grüße, and a line long enough to wrap more than once. ".repeat(6);
        let draft = Draft {
            body: RichDoc::from_plain_text(text.trim()),
            ..draft()
        };
        let raw = raw(&draft);
        let message = parse(&raw);
        let top = message.content_type().unwrap();
        assert_eq!(
            (top.ctype(), top.subtype()),
            ("multipart", Some("alternative"))
        );
        let [plain, html] = [1, 2].map(|index| message.part(index).unwrap());

        let kind = plain.content_type().unwrap();
        assert_eq!(kind.subtype(), Some("plain"));
        assert_eq!(kind.attribute("charset"), Some("utf-8"));
        assert_eq!(kind.attribute("format"), Some("flowed"));
        let read = plain.text().unwrap().replace("\r\n", "\n");
        assert_eq!(read, draft.body.to_flowed_text());
        assert!(read.contains(" \n"));

        assert_eq!(html.content_type().unwrap().subtype(), Some("html"));
        let read = html.text().unwrap().replace("\r\n", "\n");
        assert_eq!(read, draft.body.to_html());
    }

    #[test]
    fn a_reply_names_the_messages_it_answers() {
        let draft = Draft {
            reply: Some(ReplyContext {
                thread_remote_id: Some("t1".to_owned()),
                in_reply_to: "<two@example.com>".to_owned(),
                references: vec![
                    "<one@example.com>".to_owned(),
                    "<two@example.com>\r\nBcc: <eve@example.com>".to_owned(),
                ],
            }),
            ..draft()
        };
        let raw = raw(&draft);
        let message = parse(&raw);
        let ids = |list: Option<TextList<'_>>| -> Vec<String> {
            list.into_iter()
                .flat_map(|list| list.iter().map(str::to_owned).collect::<Vec<_>>())
                .collect()
        };
        assert_eq!(ids(message.in_reply_to()), ["two@example.com"]);
        let references = ids(message.references());
        assert_eq!(references.len(), 2);
        assert_eq!(references[0], "one@example.com");
        assert!(message.bcc().is_none(), "an id cannot add a header");
    }

    #[test]
    fn a_line_break_in_a_name_or_subject_cannot_add_a_header() {
        let draft = Draft {
            to: vec![Address::new(
                Some("Bo\r\nBcc: eve@example.com"),
                "bo@example.com",
            )],
            subject: "Hi\r\nBcc: eve@example.com".to_owned(),
            ..draft()
        };
        assert!(parse(&raw(&draft)).bcc().is_none());
    }
}
