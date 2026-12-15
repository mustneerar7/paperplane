//! A round profile picture, or the account's initial on a colour when there is none.

use std::sync::Arc;

use gpui::{
    AnyElement, FontWeight, Hsla, Image, ImageFormat, IntoElement, ObjectFit, ParentElement,
    Pixels, Styled, StyledImage, div, img, rgb, white,
};
use paperplane_core::Account;

const INITIAL_COLOURS: [u32; 6] = [0x1a73e8, 0x188038, 0xd93025, 0x8430ce, 0x007b83, 0xe8710a];

pub(crate) fn avatar(account: &Account, size: Pixels) -> AnyElement {
    let letter = initial(account);
    let colour = initial_colour(&account.email);
    let fallback = move || initial_circle(&letter, colour, size).into_any_element();

    match account.avatar.as_ref().and_then(|avatar| {
        let format = image_format(avatar.bytes())?;
        Some(Arc::new(Image::from_bytes(format, avatar.bytes().to_vec())))
    }) {
        Some(image) => img(image)
            .size(size)
            .flex_shrink_0()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .with_fallback(fallback)
            .into_any_element(),
        None => fallback(),
    }
}

fn initial_circle(letter: &str, colour: Hsla, size: Pixels) -> impl IntoElement {
    div()
        .size(size)
        .flex_shrink_0()
        .rounded_full()
        .bg(colour)
        .flex()
        .items_center()
        .justify_center()
        .text_color(white())
        .text_size(size * 0.45)
        .font_weight(FontWeight::MEDIUM)
        .child(letter.to_owned())
}

pub(crate) fn initial(account: &Account) -> String {
    account
        .display_name
        .iter()
        .chain(std::iter::once(&account.email))
        .find_map(|text| text.chars().find(|c| c.is_alphanumeric()))
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

fn initial_colour(email: &str) -> Hsla {
    let sum = email
        .bytes()
        .fold(0usize, |sum, b| sum.wrapping_add(usize::from(b)));
    rgb(INITIAL_COLOURS[sum % INITIAL_COLOURS.len()]).into()
}

pub(crate) fn image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(name: Option<&str>, email: &str) -> Account {
        let mut account = crate::test_support::account(email);
        account.display_name = name.map(str::to_owned);
        account
    }

    #[test]
    fn the_initial_comes_from_the_name_then_the_email() {
        assert_eq!(
            initial(&account(Some("ada Lovelace"), "x@example.com")),
            "A"
        );
        assert_eq!(initial(&account(None, "bob@example.com")), "B");
        assert_eq!(initial(&account(Some("  "), "_carl@example.com")), "C");
        assert_eq!(initial(&account(None, "@")), "?");
    }

    #[test]
    fn the_colour_is_stable_per_email() {
        assert_eq!(
            initial_colour("a@example.com"),
            initial_colour("a@example.com")
        );
    }

    #[test]
    fn formats_are_told_from_their_first_bytes() {
        assert_eq!(
            image_format(b"\x89PNG\r\n\x1a\n...."),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            image_format(&[0xff, 0xd8, 0xff, 0xe0]),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(image_format(b"GIF89a"), Some(ImageFormat::Gif));
        assert_eq!(
            image_format(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(ImageFormat::Webp)
        );
        assert_eq!(image_format(b"<html>"), None);
        assert_eq!(image_format(b""), None);
    }
}
