//! Reading CSS values. A value we do not understand counts as not being there, as in a
//! browser.

use gpui::{Hsla, Rgba, transparent_black};

use super::{Length, Sides};

/// Keeps a message from asking for a size that only breaks the layout.
const LARGEST: f32 = 4000.;

/// The name and value of each declaration in a `style` attribute, in order.
pub(super) fn declarations(style: &str) -> Vec<(String, String)> {
    split(style, |c| c == ';')
        .into_iter()
        .filter_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            let value = value.trim().to_ascii_lowercase();
            let value = value.strip_suffix("!important").unwrap_or(&value).trim();
            Some((name.trim().to_ascii_lowercase(), value.to_owned()))
        })
        .collect()
}

/// The parts of a value such as `1px solid rgb(0, 0, 0)`.
pub(super) fn words(value: &str) -> Vec<&str> {
    split(value, char::is_whitespace)
}

/// Splits outside of brackets and quotes, and leaves out empty parts.
fn split(text: &str, separates: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut parts, mut start, mut depth, mut quote) = (vec![], 0, 0_usize, None);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(open), _) => {
                if c == open {
                    quote = None;
                }
            }
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, _) if depth == 0 && separates(c) => {
                parts.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts.retain(|part| !part.trim().is_empty());
    parts
}

/// `em` is the size of the text around it. A bare number counts as pixels, as in attributes.
pub(super) fn length(value: &str, em: f32) -> Option<Length> {
    let value = value.trim();
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(value.len());
    let number: f32 = value[..end].parse().ok()?;
    let scale = match value[end..].trim() {
        "" | "px" => 1.,
        "pt" => 4. / 3.,
        "em" => em,
        "rem" => 16.,
        "ex" | "ch" => em / 2.,
        "in" => 96.,
        "cm" => 96. / 2.54,
        "%" => return Some(Length::Part((number / 100.).clamp(0., 1.))),
        _ => return None,
    };
    Some(Length::Px((number * scale).clamp(0., LARGEST)))
}

pub(super) fn pixels(value: &str, em: f32) -> Option<f32> {
    match length(value, em)? {
        Length::Px(px) => Some(px),
        Length::Part(_) => None,
    }
}

/// The one to four lengths of `margin` and the like. `auto` and percentages count as nothing.
pub(super) fn sides(value: &str, em: f32) -> Option<Sides> {
    let all: Vec<f32> = words(value)
        .into_iter()
        .map(|word| pixels(word, em).unwrap_or(0.))
        .collect();
    let (top, right, bottom, left) = match all[..] {
        [all] => (all, all, all, all),
        [y, x] => (y, x, y, x),
        [top, x, bottom] => (top, x, bottom, x),
        [top, right, bottom, left] => (top, right, bottom, left),
        _ => return None,
    };
    Some(Sides {
        top,
        right,
        bottom,
        left,
    })
}

pub(super) fn color(value: &str) -> Option<Hsla> {
    if value.trim() == "transparent" {
        return Some(transparent_black());
    }
    let color = csscolorparser::parse(value).ok()?;
    Some(
        Rgba {
            r: color.r,
            g: color.g,
            b: color.b,
            a: color.a,
        }
        .into(),
    )
}

/// The width and colour in a value such as `1px solid #ccc`.
pub(super) fn border(value: &str, em: f32) -> (f32, Option<Hsla>) {
    let words = words(value);
    if words.iter().any(|word| matches!(*word, "none" | "hidden")) {
        return (0., None);
    }
    let width = words.iter().find_map(|word| match *word {
        "thin" => Some(1.),
        "medium" => Some(3.),
        "thick" => Some(5.),
        word => pixels(word, em),
    });
    let drawn = words
        .iter()
        .any(|word| matches!(*word, "solid" | "dashed" | "dotted" | "double"));
    let default = if drawn { 3. } else { 0. };
    let color = words.iter().find_map(|word| color(word));
    (width.unwrap_or(default).min(20.), color)
}

#[cfg(test)]
mod tests {
    use gpui::rgb;

    use super::*;

    #[test]
    fn declarations_split_outside_of_brackets_and_quotes() {
        let style = "background:url(data:image/png;base64,AA==) #FFF; ;color : Red !important";
        assert_eq!(
            declarations(style),
            [
                (
                    "background".to_owned(),
                    "url(data:image/png;base64,aa==) #fff".to_owned()
                ),
                ("color".to_owned(), "red".to_owned()),
            ]
        );
    }

    #[test]
    fn lengths_are_read_in_the_units_mail_uses() {
        assert_eq!(length("12px", 14.), Some(Length::Px(12.)));
        assert_eq!(length("600", 14.), Some(Length::Px(600.)));
        assert_eq!(length("1.5em", 10.), Some(Length::Px(15.)));
        assert_eq!(length("9pt", 14.), Some(Length::Px(12.)));
        assert_eq!(length("50%", 14.), Some(Length::Part(0.5)));
        for nonsense in ["auto", "", "px", "calc(1px + 2px)", "--1px"] {
            assert_eq!(length(nonsense, 14.), None, "{nonsense}");
        }
        // Sizes that would break the layout are cut down.
        assert_eq!(length("-5px", 14.), Some(Length::Px(0.)));
        assert_eq!(length("9999999999px", 14.), Some(Length::Px(LARGEST)));
    }

    #[test]
    fn sides_follow_the_order_of_css() {
        let sides_of = |value| sides(value, 10.).map(|s| [s.top, s.right, s.bottom, s.left]);
        assert_eq!(sides_of("1px"), Some([1., 1., 1., 1.]));
        assert_eq!(sides_of("1px auto"), Some([1., 0., 1., 0.]));
        assert_eq!(sides_of("1px 2px 3px"), Some([1., 2., 3., 2.]));
        assert_eq!(sides_of("1px 2px 3px 4px"), Some([1., 2., 3., 4.]));
        assert_eq!(sides_of(""), None);
    }

    #[test]
    fn colours_and_borders_are_read() {
        let red: Hsla = rgb(0xff0000).into();
        for value in ["red", "#f00", "#ff0000", "ff0000", "rgb(255, 0, 0)"] {
            assert_eq!(color(value), Some(red), "{value}");
        }
        assert_eq!(color("inherit"), None);
        assert_eq!(border("1px solid rgb(255, 0, 0)", 14.), (1., Some(red)));
        assert_eq!(border("none", 14.), (0., None));
        assert_eq!(border("0", 14.), (0., None));
    }
}
