//! From HTML to a `RichDoc`, for an imported signature. Only what our own editor can hold is
//! kept: headings, lists, links and the four inline styles. Colours, fonts and tables go.

use paperplane_core::{self as core, BlockKind, BlockRole, MAX_LIST_DEPTH, Marks, RichDoc, Run};

use super::{Block, Container, Document, Inline, Table, Text, TextStyle, parse};

const BOLD: f32 = 600.;
/// Bold text at least this large becomes a heading. Ours are 20 and 16 pixels.
const HEADING_1_SIZE: f32 = 20.;
const HEADING_2_SIZE: f32 = 16.;
/// Margins at least this large show as a blank line.
const BLANK_LINE: f32 = 10.;

/// `None` if there is no text in it.
pub(crate) fn to_rich_doc(html: &str) -> Option<RichDoc> {
    // Widths only matter for drawing.
    let document: Document = parse(html, &|_, _| 0.)?;
    let mut writer = Writer::default();
    writer.blocks(&document.blocks, Place::default());
    let mut blocks = writer.blocks;
    while blocks.last().is_some_and(core::Block::is_empty) {
        blocks.pop();
    }
    (!blocks.is_empty()).then_some(RichDoc { blocks })
}

/// Where in the document a block is.
#[derive(Clone, Copy, Default)]
struct Place<'a> {
    /// The innermost list item around it.
    item: Option<(bool, u8)>,
    link: Option<&'a str>,
}

#[derive(Default)]
struct Writer {
    blocks: Vec<core::Block>,
    /// Set until the first line of a list item, which gets the marker.
    item: Option<BlockKind>,
    /// The margin since the last block.
    gap: f32,
}

impl Writer {
    fn blocks(&mut self, blocks: &[Block], place: Place) {
        for block in blocks {
            match block {
                Block::Text(text) => {
                    for line in lines(text, place.link) {
                        self.push(line);
                    }
                }
                Block::Flow(_, items) => {
                    let parts = items.iter().map(|item| match item {
                        Inline::Text(text) => lines(text, place.link),
                        Inline::Box(container) => inside(
                            &container.children,
                            Place {
                                link: container.link.as_deref().or(place.link),
                                ..place
                            },
                        ),
                    });
                    self.side_by_side(parts.collect());
                }
                Block::Container(container) => self.container(container, place),
                Block::Table(table) => self.table(table, place),
                Block::Rule(_) => {}
            }
        }
    }

    fn container(&mut self, container: &Container, place: Place) {
        let mut place = Place {
            link: container.link.as_deref().or(place.link),
            ..place
        };
        if let Some(marker) = &container.marker {
            let depth = place.item.map_or(0, |(_, depth)| depth + 1);
            let (ordered, depth) = (marker.text.ends_with('.'), depth.min(MAX_LIST_DEPTH));
            place.item = Some((ordered, depth));
            self.item = Some(BlockKind::ListItem { ordered, depth });
        }
        self.gap += container.style.margin.top;
        self.blocks(&container.children, place);
        self.gap += container.style.margin.bottom;
    }

    fn table(&mut self, table: &Table, place: Place) {
        self.gap += table.style.margin.top;
        for row in &table.rows {
            let cells = row.cells.iter().map(|cell| inside(&cell.children, place));
            self.side_by_side(cells.collect());
        }
        self.gap += table.style.margin.bottom;
    }

    /// Parts that share a line stay on one, such as a label and its phone number. If any has
    /// more lines, such as a logo next to an address, they go below each other.
    fn side_by_side(&mut self, parts: Vec<Vec<core::Block>>) {
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        if parts.iter().any(|part| part.len() > 1) {
            for block in parts.into_iter().flatten() {
                self.push(block);
            }
            return;
        }
        let mut line: Option<core::Block> = None;
        for block in parts.into_iter().flatten() {
            match &mut line {
                None => line = Some(block),
                Some(line) => {
                    line.kind = BlockKind::Paragraph;
                    line.runs.push(Run::plain(" "));
                    line.runs.extend(block.runs);
                }
            }
        }
        if let Some(line) = line {
            self.push(line);
        }
    }

    fn push(&mut self, mut block: core::Block) {
        let gap = std::mem::take(&mut self.gap);
        if self.blocks.is_empty() && block.is_empty() {
            return;
        }
        if let Some(item) = self.item.take() {
            block.kind = item;
        }
        let heading = |kind| matches!(kind, BlockKind::Heading1 | BlockKind::Heading2);
        if gap >= BLANK_LINE
            && let Some(last) = self.blocks.last()
            && !last.is_empty()
            && !heading(last.kind)
            && !heading(block.kind)
        {
            self.blocks.push(core::Block::empty());
        }
        self.blocks.push(block);
    }
}

fn inside(blocks: &[Block], place: Place) -> Vec<core::Block> {
    let mut writer = Writer::default();
    writer.blocks(blocks, place);
    writer.blocks
}

fn lines(text: &Text, link: Option<&str>) -> Vec<core::Block> {
    let mut lines = vec![Line::default()];
    let mut start = 0;
    for (len, style) in &text.spans {
        for (index, piece) in text.text[start..start + len].split('\n').enumerate() {
            if index > 0 {
                lines.push(Line::default());
            }
            if let Some(line) = lines.last_mut() {
                line.push(piece, style, link);
            }
        }
        start += len;
    }
    lines.into_iter().map(Line::finish).collect()
}

#[derive(Default)]
struct Line {
    runs: Vec<Run>,
    /// The size of its smallest bold text, or 0 once any text is not bold.
    heading_size: Option<f32>,
}

impl Line {
    fn push(&mut self, text: &str, style: &TextStyle, link: Option<&str>) {
        let text = text.replace('\u{a0}', " ");
        if text.is_empty() {
            return;
        }
        let bold = style.weight >= BOLD;
        if !text.trim().is_empty() {
            let size = if bold { style.size } else { 0. };
            self.heading_size = Some(self.heading_size.map_or(size, |known| known.min(size)));
        }
        let link = style.link.as_deref().or(link);
        let marks = [
            (bold, Marks::BOLD),
            (style.italic, Marks::ITALIC),
            // Links are underlined already.
            (style.underline && !style.anchor, Marks::UNDERLINE),
            (style.strike, Marks::STRIKE),
        ]
        .into_iter()
        .filter(|(has, _)| *has)
        .fold(Marks::NONE, |marks, (_, mark)| marks.with(mark));
        match self.runs.last_mut() {
            Some(run) if run.marks == marks && run.link.as_deref() == link => {
                run.text.push_str(&text);
            }
            _ => self.runs.push(Run {
                text,
                marks,
                link: link.map(str::to_owned),
            }),
        }
    }

    fn finish(mut self) -> core::Block {
        if let Some(first) = self.runs.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = self.runs.last_mut() {
            last.text = last.text.trim_end().to_owned();
        }
        self.runs.retain(|run| !run.text.is_empty());
        let kind = match self.heading_size.unwrap_or(0.) {
            size if size >= HEADING_1_SIZE => BlockKind::Heading1,
            size if size >= HEADING_2_SIZE => BlockKind::Heading2,
            _ => BlockKind::Paragraph,
        };
        if kind != BlockKind::Paragraph {
            // Headings are bold without it.
            for run in &mut self.runs {
                run.marks = run.marks.without(Marks::BOLD);
            }
        }
        core::Block {
            kind,
            runs: self.runs,
            role: BlockRole::Written,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(html: &str) -> RichDoc {
        to_rich_doc(html).unwrap()
    }

    #[test]
    fn a_gmail_signature_keeps_its_lines_styles_and_links() {
        let doc = read(
            r##"<div dir="ltr"><div><b><font color="#0b5394">Sam Lee</font></b></div>
                <div><i>Designer</i>, <a href="https://example.com/" target="_blank">Example</a></div>
                <div><br></div><div>+1 555 0100<br></div></div>"##,
        );
        assert_eq!(
            doc.plain_text(),
            "Sam Lee\nDesigner, Example\n\n+1 555 0100"
        );
        assert_eq!(doc.blocks[0].runs[0].marks, Marks::BOLD);
        let line = &doc.blocks[1].runs;
        assert_eq!(line[0].marks, Marks::ITALIC);
        assert_eq!(line[2].link.as_deref(), Some("https://example.com/"));
        assert_eq!(line[2].marks, Marks::NONE);
    }

    #[test]
    fn what_our_editor_writes_reads_back_the_same() {
        let item = |ordered, depth, text: &str| core::Block {
            kind: BlockKind::ListItem { ordered, depth },
            ..core::Block::paragraph(text)
        };
        let mut heading = core::Block::paragraph("Sam Lee");
        heading.kind = BlockKind::Heading1;
        let mut title = core::Block::paragraph("Designer");
        title.kind = BlockKind::Heading2;
        let mut styled = core::Block::paragraph("Call me");
        styled.runs[0].marks = Marks::UNDERLINE.with(Marks::STRIKE);
        let doc = RichDoc {
            blocks: vec![
                heading,
                core::Block::paragraph("Example Ltd"),
                title,
                styled,
                core::Block::empty(),
                item(true, 0, "Mornings"),
                item(false, 1, "Not Monday"),
                item(true, 0, "Evenings"),
            ],
        };
        assert_eq!(read(&doc.to_html()), doc);
    }

    #[test]
    fn tables_become_lines_and_images_their_alt_text() {
        let doc = read(
            r#"<table><tr><td><a href="https://example.com"><img src="l.png" alt="Example"></a></td>
                 <td><div>Sam Lee</div><div>Designer</div></td></tr></table>
               <table><tr><td>Phone:</td><td>555 0100</td></tr></table>"#,
        );
        assert_eq!(
            doc.plain_text(),
            "Example\nSam Lee\nDesigner\nPhone: 555 0100"
        );
        assert_eq!(
            doc.blocks[0].runs[0].link.as_deref(),
            Some("https://example.com")
        );
    }

    #[test]
    fn space_between_paragraphs_becomes_a_blank_line() {
        let doc = read("<p>Best,</p><p>Sam</p><p style='margin:0'>Designer</p>");
        assert_eq!(doc.plain_text(), "Best,\n\nSam\n\nDesigner");
    }

    #[test]
    fn a_signature_without_text_is_none() {
        assert_eq!(to_rich_doc("<div><br></div>"), None);
        assert_eq!(to_rich_doc("<img src='logo.png'>"), None);
    }
}
