//! What an element looks like: what browsers do by default, then its attributes, then its CSS.

use std::cell::RefCell;
use std::rc::Rc;

use scraper::node::Element;

use super::css::{border, color, declarations, length, pixels, sides, words};
use super::{Align, BoxStyle, Length, LineHeight, MARKER_WIDTH, Sides, TextStyle, Valign};

pub(super) const FONT_SIZE: f32 = 14.;
const LINE_HEIGHT: LineHeight = LineHeight::Times(1.5);

/// What an element hands down to the ones inside it.
#[derive(Clone)]
pub(super) struct Context {
    pub(super) text: TextStyle,
    pub(super) line_height: LineHeight,
    pub(super) align: Align,
    /// CSS set the alignment, and not the old attribute, which tables do not take over.
    pub(super) align_from_css: bool,
    /// Set by the old `align` attribute, which moves boxes too and not just text.
    pub(super) position: Align,
    pub(super) valign: Valign,
    /// Line breaks and spaces count as they are.
    pub(super) preformatted: bool,
    pub(super) case: Case,
    pub(super) list: Option<Rc<RefCell<List>>>,
    pub(super) depth: usize,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            text: TextStyle {
                size: FONT_SIZE,
                weight: 400.,
                italic: false,
                underline: false,
                strike: false,
                mono: false,
                color: None,
                background: None,
                link: None,
                anchor: false,
            },
            line_height: LINE_HEIGHT,
            align: Align::Left,
            align_from_css: false,
            position: Align::Left,
            valign: Valign::Middle,
            preformatted: false,
            case: Case::AsIs,
            list: None,
            depth: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Case {
    AsIs,
    Upper,
    Lower,
    Capitalized,
}

pub(super) struct List {
    /// The next item's number, or `None` for bullets.
    pub(super) number: Option<usize>,
    pub(super) marked: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Display {
    Inline,
    InlineBlock,
    Block,
    ListItem,
    Hidden,
}

/// An element's looks, with the context for what is in it.
pub(super) struct Look {
    pub(super) display: Display,
    pub(super) style: BoxStyle,
    pub(super) inner: Context,
    /// Sets a colour of its own.
    pub(super) coloured: bool,
    pub(super) collapsed_borders: bool,
    pub(super) spacing: Option<f32>,
}

/// `cell` is set for a table's cells: their padding, and whether they have a border.
pub(super) fn look(element: &Element, context: &Context, cell: Option<(f32, bool)>) -> Look {
    let mut look = Look {
        display: Display::Inline,
        style: BoxStyle::default(),
        inner: context.clone(),
        coloured: false,
        collapsed_borders: false,
        spacing: None,
    };
    look.inner.depth += 1;
    look.inner.text.background = None;
    if cell.is_none() && context.text.background.is_some() {
        look.inner.text.background = context.text.background;
    }
    browser_defaults(element.name(), &mut look);
    if element.name() == "a" && element.attr("href").is_some() {
        look.inner.text.anchor = true;
        look.inner.text.underline = true;
        look.inner.text.color = None;
    }
    if let Some((padding, lined)) = cell {
        look.display = Display::Block;
        look.style.padding = Sides::all(padding);
        if lined {
            look.style.border = Sides::all(1.);
        }
    }
    attributes(element, &mut look);

    let declarations = element.attr("style").map(declarations).unwrap_or_default();
    // First, since other lengths can depend on it.
    for (name, value) in &declarations {
        if name == "font-size"
            && let Some(size) = font_size(value, context.text.size)
        {
            look.inner.text.size = size;
        }
    }
    let mut hidden = false;
    for (name, value) in &declarations {
        hidden |= declaration(name, value, &mut look);
    }
    if hidden || element.attr("hidden").is_some() {
        look.display = Display::Hidden;
    }

    if matches!(element.name(), "ul" | "ol") {
        // The room for the markers is there already.
        look.style.padding.left = (look.style.padding.left - MARKER_WIDTH).max(0.);
    }

    let boxed = look.style.background.is_some() || look.style.border_width() > 0.;
    if look.display == Display::Inline {
        // Buttons are often links with padding.
        if boxed && look.style.padding != Sides::default() {
            look.display = Display::InlineBlock;
        } else {
            look.inner.text.background = look.style.background.or(look.inner.text.background);
        }
    } else if look.display == Display::InlineBlock
        && !boxed
        && look.style.padding == Sides::default()
        && look.style.width.is_none()
    {
        look.display = Display::Inline;
    }
    let color = look.inner.text.color;
    look.coloured = look.style.background.is_some()
        || look.style.border_color.is_some()
        || (color.is_some() && color != context.text.color);
    look
}

impl BoxStyle {
    fn border_width(&self) -> f32 {
        let Sides {
            top,
            right,
            bottom,
            left,
        } = self.border;
        top + right + bottom + left
    }
}

/// What browsers do without any CSS.
fn browser_defaults(name: &str, look: &mut Look) {
    let em = look.inner.text.size;
    let mut heading = |scale: f32, margin: f32| {
        look.display = Display::Block;
        look.inner.text.size = FONT_SIZE * scale;
        look.inner.text.weight = 700.;
        look.style.margin.top = FONT_SIZE * scale * margin;
        look.style.margin.bottom = FONT_SIZE * scale * margin;
    };
    match name {
        "h1" => heading(2., 0.67),
        "h2" => heading(1.5, 0.83),
        "h3" => heading(1.17, 1.),
        "h4" => heading(1., 1.33),
        "h5" => heading(0.83, 1.67),
        "h6" => heading(0.67, 2.33),
        "p" | "dl" => {
            look.display = Display::Block;
            look.style.margin.top = em;
            look.style.margin.bottom = em;
        }
        "html" | "body" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav"
        | "aside" | "address" | "figure" | "figcaption" | "form" | "fieldset" | "details"
        | "summary" | "dt" | "table" | "caption" | "hr" => look.display = Display::Block,
        "center" => {
            look.display = Display::Block;
            look.inner.align = Align::Center;
            look.inner.align_from_css = false;
            look.inner.position = Align::Center;
        }
        "dd" => {
            look.display = Display::Block;
            look.style.margin.left = 24.;
        }
        "ul" | "ol" | "menu" => {
            look.display = Display::Block;
            let nested = look.inner.list.is_some();
            let margin = if nested { 0. } else { em };
            look.style.margin.top = margin;
            look.style.margin.bottom = margin;
            look.inner.list = Some(Rc::new(RefCell::new(List {
                number: (name == "ol").then_some(1),
                marked: true,
            })));
        }
        "li" => look.display = Display::ListItem,
        "blockquote" => {
            look.display = Display::Block;
            look.style.margin.top = em / 2.;
            look.style.margin.bottom = em / 2.;
            look.style.padding.left = 12.;
            look.style.border.left = 2.;
        }
        "pre" => {
            look.display = Display::Block;
            look.style.margin.top = em;
            look.style.margin.bottom = em;
            look.inner.preformatted = true;
            look.inner.text.mono = true;
        }
        "code" | "tt" | "kbd" | "samp" => look.inner.text.mono = true,
        "th" => {
            look.inner.text.weight = 700.;
            look.inner.align = Align::Center;
        }
        "b" | "strong" => look.inner.text.weight = 700.,
        "i" | "em" | "cite" | "var" | "dfn" => look.inner.text.italic = true,
        "u" | "ins" => look.inner.text.underline = true,
        "s" | "strike" | "del" => look.inner.text.strike = true,
        "small" | "sub" | "sup" => look.inner.text.size = em / 1.2,
        "big" => look.inner.text.size = em * 1.2,
        "button" => look.display = Display::InlineBlock,
        _ => {}
    }
    if matches!(name, "table") {
        look.style.position = look.inner.position;
        look.inner.position = Align::Left;
        if !look.inner.align_from_css {
            look.inner.align = Align::Left;
        }
    }
}

fn align(value: &str) -> Option<Align> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" | "start" | "justify" => Some(Align::Left),
        "center" | "middle" => Some(Align::Center),
        "right" | "end" => Some(Align::Right),
        _ => None,
    }
}

fn valign(value: &str) -> Option<Valign> {
    match value.trim().to_ascii_lowercase().as_str() {
        "top" | "baseline" => Some(Valign::Top),
        "middle" => Some(Valign::Middle),
        "bottom" => Some(Valign::Bottom),
        _ => None,
    }
}

/// The attributes that did the styling before CSS, which mail still uses.
fn attributes(element: &Element, look: &mut Look) {
    let em = look.inner.text.size;
    let name = element.name();
    let attr = |name| element.attr(name);
    if let Some(align) = attr("align").and_then(align) {
        if matches!(name, "table" | "hr") {
            look.style.position = align;
        } else {
            look.inner.align = align;
            look.inner.align_from_css = false;
            look.inner.position = align;
        }
    }
    if let Some(valign) = attr("valign").and_then(valign) {
        look.inner.valign = valign;
    }
    if let Some(color) = attr("bgcolor").and_then(color) {
        look.style.background = Some(color);
    }
    if matches!(name, "table" | "td" | "th" | "hr") {
        look.style.width = attr("width").and_then(|v| length(v, em));
    }
    if matches!(name, "table" | "tr" | "td" | "th") {
        look.style.min_height = attr("height").map_or(0., |v| min_height(v, em));
    }
    match name {
        "font" => {
            if let Some(color) = attr("color").and_then(color) {
                look.inner.text.color = Some(color);
            }
            if let Some(size) = attr("size").and_then(|size| match size.trim() {
                "1" => Some(10.),
                "2" => Some(13.),
                "3" => Some(FONT_SIZE),
                "4" => Some(18.),
                "5" => Some(24.),
                "6" => Some(32.),
                "7" => Some(48.),
                _ => None,
            }) {
                look.inner.text.size = size;
            }
        }
        "ol" => {
            if let Some(list) = &look.inner.list
                && let Some(start) = attr("start").and_then(|v| v.trim().parse().ok())
            {
                list.borrow_mut().number = Some(start);
            }
        }
        _ => {}
    }
}

/// A large height is room for a picture, which we do not show.
fn min_height(value: &str, em: f32) -> f32 {
    pixels(value, em)
        .filter(|height| *height <= 120.)
        .unwrap_or(0.)
}

fn font_size(value: &str, parent: f32) -> Option<f32> {
    let size = match value {
        "xx-small" => 9.,
        "x-small" => 10.,
        "small" => 13.,
        "medium" => FONT_SIZE,
        "large" => 18.,
        "x-large" => 24.,
        "xx-large" => 32.,
        "smaller" => parent / 1.2,
        "larger" => parent * 1.2,
        value => match length(value, parent)? {
            Length::Px(size) => size,
            // Read again, since a part can be more than the whole here.
            Length::Part(_) => {
                value.trim_end_matches('%').trim().parse::<f32>().ok()? / 100. * parent
            }
        },
    };
    Some(size.clamp(0., 96.))
}

/// Applies one declaration, and says whether it hides the element.
fn declaration(name: &str, value: &str, look: &mut Look) -> bool {
    let em = look.inner.text.size;
    let (style, inner) = (&mut look.style, &mut look.inner);
    let zero = |value: &str| pixels(value, em).is_some_and(|size| size == 0.);
    match name {
        "display" => match value {
            "none" => return true,
            "inline" => look.display = Display::Inline,
            "inline-block" | "inline-table" | "inline-flex" => look.display = Display::InlineBlock,
            "block" | "flex" | "grid" | "table" | "flow-root" => look.display = Display::Block,
            _ => {}
        },
        "visibility" => return matches!(value, "hidden" | "collapse"),
        "opacity" | "max-height" => return zero(value),
        "color" => {
            if let Some(color) = color(value) {
                inner.text.color = Some(color);
            }
        }
        "background" | "background-color" => {
            if let Some(color) = words(value).into_iter().find_map(color) {
                style.background = (color.a > 0.).then_some(color);
            }
        }
        "font-weight" => {
            inner.text.weight = match value {
                "normal" => 400.,
                "bold" | "bolder" => 700.,
                "lighter" => 300.,
                value => value.parse().unwrap_or(inner.text.weight),
            }
        }
        "font-style" => inner.text.italic = matches!(value, "italic" | "oblique"),
        "font-family" => inner.text.mono = value.contains("mono") || value.contains("courier"),
        "text-decoration" | "text-decoration-line" => {
            let has = |line| words(value).contains(&line);
            if has("none") {
                inner.text.underline = false;
                inner.text.strike = false;
            }
            inner.text.underline |= has("underline");
            inner.text.strike |= has("line-through");
        }
        "text-transform" => {
            inner.case = match value {
                "uppercase" => Case::Upper,
                "lowercase" => Case::Lower,
                "capitalize" => Case::Capitalized,
                _ => Case::AsIs,
            }
        }
        "text-align" => {
            if let Some(align) = align(value) {
                inner.align = align;
                inner.align_from_css = true;
                if align != Align::Center {
                    inner.position = Align::Left;
                }
            }
        }
        "vertical-align" => {
            if let Some(valign) = valign(value) {
                inner.valign = valign;
            }
        }
        "white-space" => inner.preformatted = value.starts_with("pre"),
        "line-height" => {
            if let Ok(times) = value.parse::<f32>() {
                inner.line_height = LineHeight::Times(times.clamp(1., 4.));
            } else if value == "normal" {
                inner.line_height = LINE_HEIGHT;
            } else {
                match length(value, em) {
                    Some(Length::Px(px)) => inner.line_height = LineHeight::Px(px),
                    Some(Length::Part(_)) => {
                        let percent = value.trim_end_matches('%').trim().parse::<f32>();
                        let times = percent.map_or(1.5, |percent| percent / 100.);
                        inner.line_height = LineHeight::Px(times.clamp(1., 4.) * em);
                    }
                    None => {}
                }
            }
        }
        "list-style" | "list-style-type" => {
            if words(value).contains(&"none")
                && let Some(list) = &inner.list
            {
                list.borrow_mut().marked = false;
            }
        }
        "margin" => {
            if let Some(margin) = sides(value, em) {
                style.margin = margin;
            }
            let words = words(value);
            let auto = |i: usize| words.get(i) == Some(&"auto");
            if auto(words.len().min(2).saturating_sub(1)) {
                style.position = Align::Center;
            }
        }
        "margin-left" if value == "auto" => {
            style.position = if style.position == Align::Left {
                Align::Right
            } else {
                Align::Center
            };
        }
        "margin-right" if value == "auto" => {
            if style.position == Align::Right {
                style.position = Align::Center;
            }
        }
        "padding" => {
            if let Some(padding) = sides(value, em) {
                style.padding = padding;
            }
        }
        "margin-top" => set(&mut style.margin.top, value, em),
        "margin-right" => set(&mut style.margin.right, value, em),
        "margin-bottom" => set(&mut style.margin.bottom, value, em),
        "margin-left" => set(&mut style.margin.left, value, em),
        "padding-top" => set(&mut style.padding.top, value, em),
        "padding-right" => set(&mut style.padding.right, value, em),
        "padding-bottom" => set(&mut style.padding.bottom, value, em),
        "padding-left" => set(&mut style.padding.left, value, em),
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let (width, color) = border(value, em);
            match name {
                "border-top" => style.border.top = width,
                "border-right" => style.border.right = width,
                "border-bottom" => style.border.bottom = width,
                "border-left" => style.border.left = width,
                _ => style.border = Sides::all(width),
            }
            if width > 0. {
                style.border_color = color.or(style.border_color);
            }
        }
        "border-width" => {
            if let Some(border) = sides(value, em) {
                style.border = border;
            }
        }
        "border-color" => {
            style.border_color = words(value)
                .into_iter()
                .find_map(color)
                .or(style.border_color);
        }
        "border-style" => {
            if matches!(value, "none" | "hidden") {
                style.border = Sides::default();
            }
        }
        "border-radius" => {
            style.radius = words(value)
                .first()
                .map_or(0., |radius| match length(radius, em) {
                    Some(Length::Px(px)) => px,
                    Some(Length::Part(_)) => 999.,
                    None => 0.,
                });
        }
        "border-collapse" => look.collapsed_borders = value == "collapse",
        "border-spacing" => look.spacing = words(value).first().and_then(|v| pixels(v, em)),
        "width" => {
            if let Some(width) = length(value, em) {
                style.width = Some(width);
            }
        }
        "max-width" => style.max_width = pixels(value, em),
        "height" | "min-height" => style.min_height = min_height(value, em),
        _ => {}
    }
    false
}

fn set(side: &mut f32, value: &str, em: f32) {
    if let Some(size) = pixels(value, em) {
        *side = size;
    }
}
