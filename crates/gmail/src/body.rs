//! Turns a raw message into the text and HTML Paperplane stores.

use base64::Engine as _;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use mail_parser::{MessageParser, PartKind, html_to_text};
use paperplane_core::{CoreError, CoreResult, MessageBody};

// Google's docs do not say whether the padding is there, so take it either way.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

pub(crate) fn parse(raw: &str) -> CoreResult<MessageBody> {
    let unreadable = || {
        tracing::warn!("could not read a message Gmail sent");
        CoreError::Network("Gmail sent a message that could not be read".to_owned())
    };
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

    Ok(MessageBody {
        text: text.trim().to_owned(),
        html: html.map(|html| html.into_owned()),
        raw_size: i64::try_from(bytes.len()).unwrap_or(i64::MAX),
        attachments: None,
    })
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
}
