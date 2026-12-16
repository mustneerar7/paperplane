//! Gathers text into lines and lines into blocks, with a browser's rules for spaces, line
//! breaks and margins.

use super::look::{Case, Context};
use super::{Align, Block, BoxStyle, Container, Inline, LineHeight, Text, TextStyle};

/// Collects what is inside one block, and gathers text into lines.
pub(super) struct Builder {
    blocks: Vec<Block>,
    line: Vec<Inline>,
    text: String,
    spans: Vec<(usize, TextStyle)>,
    align: Align,
    line_height: LineHeight,
    position: Align,
    /// Whether a space now would add nothing, after another one or at the start of a line.
    spaced: bool,
}

impl Builder {
    pub(super) fn new(context: &Context) -> Self {
        Self {
            blocks: vec![],
            line: vec![],
            text: String::new(),
            spans: vec![],
            align: context.align,
            line_height: context.line_height,
            position: context.position,
            spaced: true,
        }
    }

    pub(super) fn text(&mut self, text: &str, context: &Context) {
        let before = self.text.len();
        let mut word_starts = true;
        for c in text.chars() {
            match c {
                // Filler that newsletters put after their preview line, and byte order marks.
                '\u{34f}' | '\u{ad}' | '\u{feff}' | '\r' => {}
                '\t' if context.preformatted => self.text.push_str("    "),
                c if c.is_ascii_whitespace() && !context.preformatted => {
                    if !self.spaced {
                        self.text.push(' ');
                        self.spaced = true;
                    }
                    word_starts = true;
                }
                c => {
                    match context.case {
                        Case::Upper => self.text.extend(c.to_uppercase()),
                        Case::Lower => self.text.extend(c.to_lowercase()),
                        Case::Capitalized if word_starts => self.text.extend(c.to_uppercase()),
                        _ => self.text.push(c),
                    }
                    self.spaced = c == '\n';
                    word_starts = !c.is_alphanumeric() && c != '\'' && c != '’';
                }
            }
        }
        self.span(self.text.len() - before, context);
    }

    fn span(&mut self, len: usize, context: &Context) {
        if len == 0 {
            return;
        }
        match self.spans.last_mut() {
            Some((last, style)) if *style == context.text => *last += len,
            _ => self.spans.push((len, context.text.clone())),
        }
    }

    pub(super) fn line_break(&mut self) {
        if !self.line.is_empty() {
            self.flush();
            return;
        }
        self.trim_space();
        self.text.push('\n');
        match self.spans.last_mut() {
            Some((len, _)) => *len += 1,
            None => self.spans.push((1, Context::default().text)),
        }
        self.spaced = true;
    }

    pub(super) fn inline_box(&mut self, container: Container) {
        // An empty one can still be a coloured shape or a gap, but a bare one is nothing.
        if container.children.is_empty() && container.style == BoxStyle::default() {
            return;
        }
        if let Some((before, after)) = self.text.rsplit_once('\n') {
            // Only this line goes next to the box.
            let after = after.len();
            let before = before.len();
            let rest = self.split_off(before + 1, after);
            self.trim_break();
            self.flush_text();
            (self.text, self.spans) = rest;
        }
        self.text_to_line();
        self.line.push(Inline::Box(container));
        self.spaced = false;
    }

    /// Takes the last `len` bytes of text, which start at `at`.
    fn split_off(&mut self, at: usize, len: usize) -> (String, Vec<(usize, TextStyle)>) {
        let text = self.text.split_off(at);
        let (mut left, mut spans) = (len, vec![]);
        while left > 0
            && let Some((span, style)) = self.spans.pop()
        {
            let taken = span.min(left);
            spans.insert(0, (taken, style.clone()));
            left -= taken;
            if span > taken {
                self.spans.push((span - taken, style));
            }
        }
        (text, spans)
    }

    pub(super) fn container(&mut self, container: Container) {
        let plain = container.marker.is_none()
            && container.link.is_none()
            && container.style == BoxStyle::default();
        if !plain {
            self.block(Block::Container(container));
            return;
        }
        // A box that adds nothing would only make the layout deeper.
        let mut children = container.children.into_iter();
        if let Some(first) = children.next() {
            self.block(first);
        }
        // The margins between these are settled already.
        self.blocks.extend(children);
    }

    pub(super) fn block(&mut self, mut block: Block) {
        self.flush();
        if let Some(style) = box_style(&mut block) {
            if style.position == Align::Left {
                style.position = self.position;
            }
            // Between two blocks, the larger margin counts, and not both.
            if let Some(before) = self.blocks.last_mut().and_then(box_style) {
                style.margin.top = (style.margin.top - before.margin.bottom).max(0.);
            }
        }
        self.blocks.push(block);
    }

    fn shorten(&mut self, bytes: usize) {
        self.text.truncate(self.text.len() - bytes);
        if let Some((len, _)) = self.spans.last_mut() {
            *len -= bytes;
            if *len == 0 {
                self.spans.pop();
            }
        }
    }

    fn trim_space(&mut self) {
        if self.text.ends_with(' ') {
            self.shorten(1);
        }
    }

    /// A line break at the end of a block does not start another line.
    fn trim_break(&mut self) {
        if self.text.ends_with('\n') {
            self.shorten(1);
        }
    }

    fn take_text(&mut self) -> Option<Text> {
        let text = std::mem::take(&mut self.text);
        let spans = std::mem::take(&mut self.spans);
        let size_of = |(len, style): &(usize, TextStyle)| (style.size, *len);
        let mut sizes: Vec<(f32, usize)> = vec![];
        for (size, len) in spans.iter().map(size_of) {
            match sizes.iter_mut().find(|(known, _)| *known == size) {
                Some((_, total)) => *total += len,
                None => sizes.push((size, len)),
            }
        }
        let (size, _) = sizes.into_iter().max_by_key(|(_, len)| *len)?;
        Some(Text {
            text: text.into(),
            spans,
            size,
            line_height: self.line_height,
            align: self.align,
        })
    }

    fn text_to_line(&mut self) {
        if let Some(text) = self.take_text() {
            self.line.push(Inline::Text(text));
        }
    }

    fn flush_text(&mut self) {
        if let Some(text) = self.take_text() {
            self.blocks.push(Block::Text(text));
        }
    }

    fn flush(&mut self) {
        self.trim_space();
        self.spaced = true;
        if !self.line.is_empty() {
            self.text_to_line();
            let line = std::mem::take(&mut self.line);
            self.blocks.push(Block::Flow(self.align, line));
            return;
        }
        // `<div><br></div>` is how many editors write an empty line.
        if self.text != "\n" {
            self.trim_break();
        } else {
            self.text = " ".to_owned();
        }
        self.flush_text();
    }

    pub(super) fn finish(mut self) -> Vec<Block> {
        self.flush();
        self.blocks
    }
}

pub(super) fn box_style(block: &mut Block) -> Option<&mut BoxStyle> {
    match block {
        Block::Text(_) | Block::Flow(..) => None,
        Block::Container(container) => Some(&mut container.style),
        Block::Table(table) => Some(&mut table.style),
        Block::Rule(style) => Some(style),
    }
}
