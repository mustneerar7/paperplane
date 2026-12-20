//! Turns a raw message into the text, HTML and list of files that Paperplane stores.

use std::collections::HashSet;

use base64::Engine as _;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use mail_parser::{Message, MessageParser, MessagePart, PartKind, PartRole, html_to_text};
use paperplane_core::{Attachment, CoreError, CoreResult, MessageAttachment, MessageBody};
use percent_encoding::percent_decode_str;

// Google's docs do not say whether the padding is there, so take it either way.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

fn unreadable() -> CoreError {
    tracing::warn!("could not read a message Gmail sent");
    CoreError::Network("Gmail sent a message that could not be read".to_owned())
}

/// The content of the files at these positions, in the same order.
pub(crate) fn contents(raw: &str, positions: &[u32]) -> CoreResult<Vec<Vec<u8>>> {
    let bytes = BASE64.decode(raw).map_err(|_| unreadable())?;
    let message = MessageParser::new().parse(&bytes).ok_or_else(unreadable)?;
    let files: Vec<_> = files(&message).collect();
    let content = |position: &u32| {
        let index = usize::try_from(*position).ok()?;
        Some(files.get(index)?.decoded().into_owned())
    };
    let contents: Option<_> = positions.iter().map(content).collect();
    contents.ok_or(CoreError::NotFound("attachment"))
}

pub(crate) fn parse(raw: &str) -> CoreResult<MessageBody> {
    let bytes = BASE64.decode(raw).map_err(|_| unreadable())?;
    let message = MessageParser::new().parse(&bytes).ok_or_else(unreadable)?;

    let html = message
        .html_body()
        .find(|part| matches!(part.kind(), PartKind::Html))
        .and_then(|part| part.text());
    // Some senders include a plain part but leave it blank, so that counts as none.
    let text = message
        .text_body()
        .find(|part| matches!(part.kind(), PartKind::Text))
        .and_then(|part| part.text())
        .filter(|text| !text.trim().is_empty())
        .map(|text| text.replace("\r\n", "\n"))
        .or_else(|| html.as_deref().map(html_to_text))
        .unwrap_or_default();

    let attachments = attachments(&message, html.as_deref().unwrap_or_default());
    Ok(MessageBody {
        text: text.trim().to_owned(),
        html: html.map(|html| html.into_owned()),
        raw_size: i64::try_from(bytes.len()).unwrap_or(i64::MAX),
        attachments: Some(attachments),
    })
}

/// The parts of the message that are files, in its order. Their index is the stored position,
/// so a change here would make stored lists name the wrong files.
fn files<'m>(message: &'m Message<'_>) -> impl Iterator<Item = MessagePart<'m>> {
    // `Message::attachments` leaves out pictures that a message without HTML has in its text,
    // as Apple Mail sends them, and the one part of a message that is only a picture.
    let parts = message.root().parts();
    parts.filter(|part| part.is_attachment() || part.role() == PartRole::MediaBody)
}

fn attachments(message: &Message<'_>, html: &str) -> Vec<MessageAttachment> {
    let shown = shown_ids(html);
    let is_shown = |part: &MessagePart| part.content_id().is_some_and(|id| shown.contains(id));
    (0..)
        .zip(files(message))
        .map(|(position, part)| {
            let mime_type = part
                .content_type()
                .and_then(|t| Some(format!("{}/{}", t.ctype(), t.subtype()?)));
            MessageAttachment {
                position,
                file: Attachment::received(
                    part.attachment_name(),
                    &mime_type.unwrap_or_default(),
                    part.decoded_len(),
                ),
                inline: is_shown(&part),
            }
        })
        .collect()
}

/// The Content-IDs of the parts that the HTML shows, from links such as `cid:logo@example.com`.
fn shown_ids(html: &str) -> HashSet<String> {
    let links = html.to_ascii_lowercase();
    let links = links.match_indices("cid:").map(|(start, link)| {
        let rest = &html[start + link.len()..];
        let end = rest.find(|c: char| c.is_whitespace() || "\"'<>()&".contains(c));
        &rest[..end.unwrap_or(rest.len())]
    });
    links
        .map(|id| percent_decode_str(id).decode_utf8_lossy().into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};

    use super::*;

    fn parsed(message: &[u8]) -> MessageBody {
        parse(&URL_SAFE.encode(message)).unwrap()
    }

    #[test]
    fn both_versions_of_a_message_are_kept() {
        let raw = b"Subject: Hi\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n\
            --b\r\nContent-Type: text/plain; charset=utf-8\r\n\
            Content-Transfer-Encoding: quoted-printable\r\n\r\nCaf=C3=A9\r\nat noon\r\n\
            --b\r\nContent-Type: text/html\r\n\r\n<p>Rich</p>\r\n--b--\r\n";
        let body = parsed(raw);
        assert_eq!(body.text, "Caf\u{e9}\nat noon");
        assert!(body.html.unwrap().contains("<p>Rich</p>"));
        assert_eq!(body.raw_size, i64::try_from(raw.len()).unwrap());
    }

    #[test]
    fn html_only_mail_gets_its_text_without_scripts_or_styles() {
        let body = parsed(
            b"Content-Type: text/html\r\n\r\n<style>p{color:red}</style><p>Tom &amp; Ann</p>\
              <script>alert(1)</script><img src=\"https://tracker.example/x.png\"><p>Bye</p>",
        );
        assert_eq!(body.text, "Tom & Ann\nBye");
    }

    #[test]
    fn a_blank_plain_part_falls_back_to_the_html() {
        let body = parsed(
            b"Content-Type: multipart/alternative; boundary=b\r\n\r\n\
              --b\r\nContent-Type: text/plain\r\n\r\n \r\n\
              --b\r\nContent-Type: text/html\r\n\r\n<p>Rich</p>\r\n--b--\r\n",
        );
        assert_eq!(body.text, "Rich");
    }

    #[test]
    fn attachments_are_not_part_of_the_text() {
        let body = parsed(
            b"Content-Type: multipart/mixed; boundary=b\r\n\r\n\
              --b\r\nContent-Type: text/plain\r\n\r\nSee attached\r\n\
              --b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment\r\n\
              Content-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--b--\r\n",
        );
        assert_eq!(body.text, "See attached");
        assert_eq!(body.html, None);
    }

    #[test]
    fn older_charsets_are_decoded() {
        let body =
            parsed(b"Content-Type: text/plain; charset=iso-2022-jp\r\n\r\n\x1b$B$3$s$K$A$O\x1b(B");
        assert_eq!(body.text, "\u{3053}\u{3093}\u{306b}\u{3061}\u{306f}");
    }

    #[test]
    fn padding_is_optional_and_nonsense_is_an_error() {
        let raw = b"Subject: Hi\r\n\r\nHello";
        assert_eq!(parse(&URL_SAFE_NO_PAD.encode(raw)).unwrap().text, "Hello");
        assert!(matches!(parse("not base64!"), Err(CoreError::Network(_))));
    }
    /// Each file's name, type and size, and whether the HTML shows it.
    fn listed(message: &str) -> Vec<(String, String, i64, bool)> {
        let files = parsed(message.replace('\n', "\r\n").as_bytes()).attachments;
        let files = files.unwrap();
        let positions: Vec<_> = files.iter().map(|f| f.position).collect();
        assert_eq!(positions, (0..).take(files.len()).collect::<Vec<_>>());
        files
            .into_iter()
            .map(|f| (f.file.name, f.file.mime_type, f.file.size, f.inline))
            .collect()
    }

    fn file(name: &str, mime_type: &str, size: i64, inline: bool) -> (String, String, i64, bool) {
        (name.to_owned(), mime_type.to_owned(), size, inline)
    }

    #[test]
    fn files_pictures_in_the_html_and_attached_messages_are_listed() {
        let message = "Content-Type: multipart/mixed; boundary=m\n\n\
            --m\nContent-Type: multipart/related; boundary=r\n\n\
            --r\nContent-Type: text/html\n\n<img src=\"CID:logo%40example.com\">\n\
            --r\nContent-Type: IMAGE/PNG; name=\"=?UTF-8?B?bG9nw7YucG5n?=\"\n\
            Content-ID: <logo@example.com>\nContent-Transfer-Encoding: base64\n\niVBO\n\
            --r\nContent-Type: image/png; name=unused.png\n\
            Content-ID: <logo@example.com2>\n\nPNG\n--r--\n\
            --m\nContent-Type: application/pdf\nContent-Transfer-Encoding: base64\n\
            Content-Disposition: attachment; filename*=UTF-8''..%2Fcaf%C3%A9.pdf\n\nJVBERi0=\n\
            --m\nContent-Type: message/rfc822\n\nSubject: Inner\n\
            Content-Type: multipart/mixed; boundary=i\n\n\
            --i\nContent-Type: application/zip; name=inner.zip\n\nPK\n--i--\n\
            --m--\n";
        let files = listed(message);
        assert_eq!(
            files[..3],
            [
                file("log\u{f6}.png", "image/png", 3, true),
                file("unused.png", "image/png", 3, false),
                file("_caf\u{e9}.pdf", "application/pdf", 5, false),
            ]
        );
        let raw = URL_SAFE.encode(message.replace('\n', "\r\n"));
        let read = |positions: &[u32]| contents(&raw, positions);
        assert_eq!(
            read(&[2, 0]),
            Ok(vec![b"%PDF-".to_vec(), b"\x89PN".to_vec()])
        );
        let all = read(&[0, 1, 2, 3]).unwrap();
        let sizes: Vec<_> = all
            .iter()
            .map(|c| i64::try_from(c.len()).unwrap())
            .collect();
        assert_eq!(sizes, files.iter().map(|f| f.2).collect::<Vec<_>>());
        assert!(all[3].starts_with(b"Subject: Inner"));
        assert_eq!(read(&[0, 4]), Err(CoreError::NotFound("attachment")));

        let [(name, mime_type, ..)] = &files[3..] else {
            panic!("the attached message is one file: {files:?}");
        };
        assert_eq!(name, "Forwarded message.eml");
        assert_eq!(mime_type, "message/rfc822");
    }

    #[test]
    fn pictures_in_mail_without_html_are_listed() {
        let in_text = "Content-Type: multipart/mixed; boundary=b\n\n\
            --b\nContent-Type: text/plain\n\nLook\n\
            --b\nContent-Type: image/jpeg; name=photo.jpg\n\
            Content-Disposition: inline; filename=photo.jpg\n\nJPG\n--b--\n";
        assert_eq!(listed(in_text), [file("photo.jpg", "image/jpeg", 3, false)]);
        let alone = "Content-Type: image/png\n\nPNG";
        assert_eq!(
            listed(alone),
            [file("attachment.png", "image/png", 3, false)]
        );
    }

    #[test]
    fn a_message_without_files_has_an_empty_list() {
        assert_eq!(listed("Subject: Hi\n\nHello"), []);
        let both = "Content-Type: multipart/alternative; boundary=b\n\n\
            --b\nContent-Type: text/plain\n\nHi\n\
            --b\nContent-Type: text/html\n\n<p>Hi</p>\n--b--\n";
        assert_eq!(listed(both), []);
    }

    #[test]
    fn links_to_parts_end_where_the_html_ends_them() {
        let ids = shown_ids("<img src='cid:a@x'><p style=\"background:url(cid:b@x)\">cid:\u{130}c");
        let expected = ["a@x", "b@x", "\u{130}c"].map(str::to_owned);
        assert_eq!(ids, HashSet::from(expected));
    }
}
