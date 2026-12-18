//! HTML mail, turned into GPUI elements.
//!
//! `parse` reads a message into a `Document`: plain data holding only what we know how to
//! draw. So scripts, forms and frames are gone by then, and so are remote images, which would
//! tell the sender when the message was read; their alt text stands in for them. `render`
//! draws the document. `rich` turns one into the formatted text our own editor works with.
//!
//! This is not a browser. It knows the part of HTML and CSS that mail is written in: nested
//! tables, boxes, and text with inline styles.

mod css;
mod lines;
mod look;
mod parse;
mod render;
mod rich;

use gpui::{Hsla, SharedString};

pub(crate) use parse::parse;
pub(crate) use render::{font, render};
pub(crate) use rich::to_rich_doc;

/// The room for a list item's bullet or number, in pixels.
pub(crate) const MARKER_WIDTH: f32 = 24.;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Document {
    blocks: Vec<Block>,
    /// The colour of the page.
    background: Option<Hsla>,
    /// The message brings colours of its own, which senders pick for a white page.
    coloured: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Block {
    Text(Text),
    /// Text and boxes next to each other, such as a row of buttons.
    Flow(Align, Vec<Inline>),
    Container(Container),
    Table(Table),
    Rule(BoxStyle),
}

#[derive(Debug, Clone, PartialEq)]
enum Inline {
    Text(Text),
    Box(Container),
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Container {
    style: BoxStyle,
    /// Where it goes next to taller boxes on its line.
    valign: Valign,
    /// A list item's bullet or number.
    marker: Option<Text>,
    link: Option<SharedString>,
    children: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
struct Table {
    style: BoxStyle,
    spacing: f32,
    columns: Vec<Column>,
    rows: Vec<Row>,
}

/// GPUI lays out each row by itself, so the rows line up only because every cell of a column
/// asks for the same width.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Column {
    width: Option<Length>,
    /// The widest word, and the widest line, in pixels.
    min: f32,
    max: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Row {
    background: Option<Hsla>,
    cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq)]
struct Cell {
    style: BoxStyle,
    valign: Valign,
    /// How many columns it covers.
    span: usize,
    children: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
struct Text {
    text: SharedString,
    /// Lengths in bytes, which add up to the text's.
    spans: Vec<(usize, TextStyle)>,
    /// GPUI shapes a text in one size, so this is the size most of it has.
    size: f32,
    line_height: LineHeight,
    align: Align,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextStyle {
    size: f32,
    weight: f32,
    italic: bool,
    underline: bool,
    strike: bool,
    mono: bool,
    color: Option<Hsla>,
    background: Option<Hsla>,
    link: Option<SharedString>,
    /// In a link, whose colour is not the text's. A button has this without a `link`.
    anchor: bool,
}

/// All lengths are in pixels.
#[derive(Debug, Clone, Default, PartialEq)]
struct BoxStyle {
    margin: Sides,
    padding: Sides,
    border: Sides,
    border_color: Option<Hsla>,
    radius: f32,
    background: Option<Hsla>,
    width: Option<Length>,
    max_width: Option<f32>,
    min_height: f32,
    /// Where it goes when it is narrower than what it is in.
    position: Align,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Sides {
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Length {
    Px(f32),
    /// A part of the container's width, where 1 is all of it.
    Part(f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LineHeight {
    Times(f32),
    Px(f32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Valign {
    Top,
    #[default]
    Middle,
    Bottom,
}

impl Sides {
    fn all(size: f32) -> Self {
        Self {
            top: size,
            right: size,
            bottom: size,
            left: size,
        }
    }

    fn horizontal(self) -> f32 {
        self.left + self.right
    }
}

impl Column {
    /// How wide it is, given the room.
    fn wanted(&self) -> f32 {
        match self.width {
            Some(Length::Px(width)) => width.max(self.min),
            Some(Length::Part(_)) | None => self.max,
        }
    }
}

impl TextStyle {
    pub(crate) fn size(&self) -> f32 {
        self.size
    }
}
