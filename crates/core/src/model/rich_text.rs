//! The formatted text of a message body or signature: a list of blocks, each a run of styled
//! text. Only the data lives here; `rich_edit.rs` holds the editing rules and `rich_output.rs`
//! writes it as HTML and plain text.

/// The deepest level of a list, counting from 0.
pub const MAX_LIST_DEPTH: u8 = 3;

/// A body as blocks, top to bottom. An empty document has no blocks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RichDoc {
    pub blocks: Vec<Block>,
}

impl RichDoc {
    /// One paragraph per line of `text`, unstyled.
    pub fn from_plain_text(text: &str) -> Self {
        Self {
            blocks: text.lines().map(Block::paragraph).collect(),
        }
    }

    /// Whether it holds no text, ignoring empty paragraphs.
    pub fn is_empty(&self) -> bool {
        self.blocks.iter().all(|block| !block.has_text())
    }

    /// Whether the user has written nothing. The signature and the quote of a reply are there
    /// without any typing.
    pub fn is_unwritten(&self) -> bool {
        self.blocks
            .iter()
            .all(|block| block.role != BlockRole::Written || !block.has_text())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub runs: Vec<Run>,
    pub role: BlockRole,
}

/// Which part of the message a block is in, so the parts Paperplane put there can be found
/// again after the user has edited around them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlockRole {
    #[default]
    Written,
    Signature,
    /// The message a reply or forward is about, with the lines that introduce it.
    Quoted,
}

impl Block {
    pub fn empty() -> Self {
        Self {
            kind: BlockKind::Paragraph,
            runs: Vec::new(),
            role: BlockRole::Written,
        }
    }

    pub fn paragraph(text: &str) -> Self {
        Self {
            kind: BlockKind::Paragraph,
            runs: vec![Run::plain(text)],
            role: BlockRole::Written,
        }
    }

    /// Whether it holds more than spaces.
    pub(super) fn has_text(&self) -> bool {
        self.runs.iter().any(|run| !run.text.trim().is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading1,
    Heading2,
    /// `depth` counts from 0 for a top-level item.
    ListItem {
        ordered: bool,
        depth: u8,
    },
    Quote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub marks: Marks,
    pub link: Option<String>,
}

impl Run {
    pub fn plain(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            marks: Marks::NONE,
            link: None,
        }
    }
}

/// The inline styles of a run, as a set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Marks(u8);

impl Marks {
    pub const NONE: Self = Self(0);
    pub const BOLD: Self = Self(1);
    pub const ITALIC: Self = Self(1 << 1);
    pub const UNDERLINE: Self = Self(1 << 2);
    pub const STRIKE: Self = Self(1 << 3);
    const ALL: u8 = 0b1111;

    /// Unknown bits, such as from a newer version of the app, are dropped.
    pub fn from_bits(bits: u8) -> Self {
        Self(bits & Self::ALL)
    }

    pub fn bits(self) -> u8 {
        self.0
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_becomes_one_paragraph_per_line() {
        let doc = RichDoc::from_plain_text("Hi Ana,\n\nSee you Monday.");
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(doc.blocks[2], Block::paragraph("See you Monday."));
        assert!(!doc.is_empty());
        assert!(RichDoc::from_plain_text("\n  \n").is_empty());
    }

    #[test]
    fn marks_combine_as_a_set() {
        let marks = Marks::BOLD.with(Marks::ITALIC);
        assert!(marks.contains(Marks::BOLD));
        assert!(!marks.contains(Marks::UNDERLINE));
        assert_eq!(marks.without(Marks::BOLD), Marks::ITALIC);
        assert_eq!(Marks::from_bits(0xff).bits(), 0b1111);
    }
}
