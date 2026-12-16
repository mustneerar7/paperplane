//! From HTML to a `Document`.

use std::cell::Cell as StdCell;

use css_inline::CssInliner;
use ego_tree::iter::Edge;
use gpui::{Hsla, SharedString};
use scraper::node::Element;
use scraper::{ElementRef, Html, Node};

use super::css::pixels;
use super::lines::{Builder, box_style};
use super::look::{self, Context, Display, FONT_SIZE, Look};
use super::{
    Align, Block, BoxStyle, Cell, Column, Container, Document, Inline, Length, MARKER_WIDTH, Row,
    Table, Text, TextStyle, Valign,
};

/// The parser and GPUI both recurse into nested elements, so nesting has to end somewhere.
/// Text further down is kept, without its looks.
const MAX_DEPTH: usize = 80;

/// The CSS inliner recurses without a limit, so past this depth a message goes without its
/// `<style>` rules. GPUI's background threads have half a megabyte of stack on macOS.
const MAX_INLINER_DEPTH: usize = 200;

/// GPUI lays out the whole message for every frame, so a huge one would make scrolling slow.
const MAX_LENGTH: usize = 2_000_000;
const MAX_ELEMENTS: usize = 20_000;

/// Reads a message. `None` if there is nothing to show, or too much to draw smoothly.
/// `measure` tells how wide a piece of text is, in pixels.
pub(crate) fn parse(html: &str, measure: &dyn Fn(&str, &TextStyle) -> f32) -> Option<Document> {
    if html.len() > MAX_LENGTH {
        return None;
    }
    let mut page = Html::parse_document(html);
    if page.tree.nodes().count() > MAX_ELEMENTS {
        return None;
    }
    let has_rules = page
        .tree
        .nodes()
        .any(|node| matches!(node.value(), Node::Element(e) if e.name() == "style"));
    if has_rules && depth(&page) <= MAX_INLINER_DEPTH {
        let inliner = CssInliner::options()
            .load_remote_stylesheets(false)
            .keep_style_tags(false)
            .build();
        if let Ok(inlined) = inliner.inline(html) {
            page = Html::parse_document(&inlined);
        }
    }

    let parser = Parser {
        measure,
        background: StdCell::new(None),
        coloured: StdCell::new(false),
        has_text: StdCell::new(false),
    };
    let context = Context::default();
    let mut out = Builder::new(&context);
    parser.element(page.root_element(), &context, &mut out);
    let mut blocks = out.finish();
    if let Some(style) = blocks.first_mut().and_then(box_style) {
        style.margin.top = 0.;
    }
    if let Some(style) = blocks.last_mut().and_then(box_style) {
        style.margin.bottom = 0.;
    }
    parser.has_text.get().then(|| Document {
        blocks,
        background: parser.background.get(),
        coloured: parser.coloured.get(),
    })
}

/// How many elements are inside one another at most. Goes step by step, not by recursion.
fn depth(page: &Html) -> usize {
    let (mut depth, mut deepest) = (0_usize, 0);
    for edge in page.tree.root().traverse() {
        match edge {
            Edge::Open(_) => depth += 1,
            Edge::Close(_) => depth -= 1,
        }
        deepest = deepest.max(depth);
    }
    deepest
}

struct Parser<'a> {
    measure: &'a dyn Fn(&str, &TextStyle) -> f32,
    background: StdCell<Option<Hsla>>,
    coloured: StdCell<bool>,
    has_text: StdCell<bool>,
}

impl Parser<'_> {
    fn children(&self, element: ElementRef, context: &Context, out: &mut Builder) {
        for child in element.children() {
            match child.value() {
                Node::Text(text) => self.text(text, context, out),
                Node::Element(_) => {
                    if let Some(child) = ElementRef::wrap(child) {
                        self.element(child, context, out);
                    }
                }
                _ => {}
            }
        }
    }

    fn text(&self, text: &str, context: &Context, out: &mut Builder) {
        // Senders hide text by making it tiny.
        if context.text.size < 2. {
            return;
        }
        if !text.trim().is_empty() {
            self.has_text.set(true);
        }
        out.text(text, context);
    }

    fn element(&self, element: ElementRef, context: &Context, out: &mut Builder) {
        let name = element.value().name();
        if matches!(
            name,
            "head"
                | "script"
                | "style"
                | "title"
                | "template"
                | "noscript"
                | "iframe"
                | "object"
                | "embed"
                | "svg"
                | "math"
                | "video"
                | "audio"
                | "canvas"
                | "input"
                | "select"
                | "textarea"
        ) {
            return;
        }
        if context.depth >= MAX_DEPTH {
            for node in element.descendants() {
                let hidden = node.parent().is_some_and(|parent| {
                    matches!(parent.value(), Node::Element(e) if matches!(e.name(), "script" | "style"))
                });
                if let Node::Text(text) = node.value()
                    && !hidden
                {
                    self.text(text, context, out);
                }
            }
            return;
        }

        let mut look = self.look(element.value(), context, None);
        if look.display == Display::Hidden {
            return;
        }
        if name == "body" {
            self.background.set(look.style.background.take());
        }
        match name {
            "br" => out.line_break(),
            "hr" => out.block(Block::Rule(look.style)),
            "img" => self.image(element.value(), &look, out),
            "table" => self.table(element, look, out),
            _ => {
                let link = (name == "a")
                    .then(|| link(element.value().attr("href")?))
                    .flatten();
                match look.display {
                    Display::Inline => {
                        if link.is_some() {
                            look.inner.text.link = link;
                        }
                        self.children(element, &look.inner, out);
                    }
                    Display::InlineBlock => {
                        out.inline_box(self.container(element, look, link, None));
                    }
                    Display::Block | Display::ListItem => {
                        let marker = (look.display == Display::ListItem)
                            .then(|| marker(&look.inner))
                            .flatten();
                        let container = self.container(element, look, link, marker);
                        out.container(container);
                    }
                    Display::Hidden => {}
                }
            }
        }
    }

    fn container(
        &self,
        element: ElementRef,
        mut look: Look,
        link: Option<SharedString>,
        marker: Option<Text>,
    ) -> Container {
        // The box takes the clicks, and one click must not open the link twice.
        if link.is_some() {
            look.inner.text.link = None;
        }
        let mut children = Builder::new(&look.inner);
        self.children(element, &look.inner, &mut children);
        Container {
            style: look.style,
            valign: look.inner.valign,
            marker,
            link,
            children: children.finish(),
        }
    }

    fn image(&self, image: &Element, look: &Look, out: &mut Builder) {
        let tiny = |name| {
            image
                .attr(name)
                .and_then(|value| pixels(value, 0.))
                .is_some_and(|size| size < 3.)
        };
        let alt = image.attr("alt").unwrap_or_default().trim();
        // Tiny images are trackers and spacers.
        if !alt.is_empty() && !tiny("width") && !tiny("height") {
            self.text(alt, &look.inner, out);
        }
    }

    fn table(&self, table: ElementRef, look: Look, out: &mut Builder) {
        let attr = |name| table.value().attr(name).and_then(|v| pixels(v, FONT_SIZE));
        let padding = attr("cellpadding").unwrap_or(1.);
        let lined = attr("border").is_some_and(|width| width > 0.);
        let spacing = if look.collapsed_borders {
            0.
        } else {
            look.spacing.or(attr("cellspacing")).unwrap_or(2.)
        };

        let mut lines = vec![];
        for child in table.child_elements() {
            let section = self.look(child.value(), &look.inner, None);
            match child.value().name() {
                _ if section.display == Display::Hidden => {}
                "caption" => self.element(child, &look.inner, out),
                "tr" => lines.push((child, section)),
                "thead" | "tbody" | "tfoot" => lines.extend(
                    child
                        .child_elements()
                        .map(|row| (row, self.look(row.value(), &section.inner, None)))
                        .filter(|(_, look)| look.display != Display::Hidden),
                ),
                _ => {}
            }
        }

        let mut rows: Vec<Row> = vec![];
        // For each column, how many more rows a cell from above reaches into.
        let mut taken: Vec<usize> = vec![];
        for (line, look) in lines {
            let mut row = Row {
                background: look.style.background,
                cells: vec![],
            };
            let mut column = 0;
            let mut fill = |row: &mut Row, column: &mut usize| {
                while let Some(left) = taken.get_mut(*column).filter(|left| **left > 0) {
                    *left -= 1;
                    *column += 1;
                    row.cells.push(Cell::empty(1));
                }
            };
            let mut reaching = vec![];
            for cell in line.child_elements() {
                let number = |name| cell.value().attr(name).and_then(|v| v.trim().parse().ok());
                let mut cell_look = self.look(cell.value(), &look.inner, Some((padding, lined)));
                if cell_look.display == Display::Hidden {
                    continue;
                }
                fill(&mut row, &mut column);
                if look.style.min_height > cell_look.style.min_height {
                    cell_look.style.min_height = look.style.min_height;
                }
                // Cells that touch share one border.
                if spacing == 0. {
                    if row.cells.last().is_some_and(|c| c.style.border.right > 0.) {
                        cell_look.style.border.left = 0.;
                    }
                    let above = rows.last().and_then(|row| row.cells.last());
                    if above.is_some_and(|c| c.style.border.bottom > 0.) {
                        cell_look.style.border.top = 0.;
                    }
                }
                let span = number("colspan").unwrap_or(1_usize).clamp(1, 50);
                let below = number("rowspan").unwrap_or(1_usize).clamp(1, 500) - 1;
                if below > 0 {
                    reaching.extend((column..column + span).map(|column| (column, below)));
                }
                column += span;
                let mut children = Builder::new(&cell_look.inner);
                self.children(cell, &cell_look.inner, &mut children);
                row.cells.push(Cell {
                    valign: cell_look.inner.valign,
                    style: cell_look.style,
                    span,
                    children: children.finish(),
                });
            }
            fill(&mut row, &mut column);
            for (column, below) in reaching {
                if taken.len() <= column {
                    taken.resize(column + 1, 0);
                }
                taken[column] = below;
            }
            if !row.cells.is_empty() {
                rows.push(row);
            }
        }
        if rows.is_empty() {
            return;
        }
        let columns = self.columns(&mut rows);
        out.block(Block::Table(Table {
            style: look.style,
            spacing,
            columns,
            rows,
        }));
    }

    /// Works out the columns, and takes the widths off the cells that set them.
    fn columns(&self, rows: &mut [Row]) -> Vec<Column> {
        let count = rows
            .iter()
            .map(|row| row.cells.iter().map(|cell| cell.span).sum())
            .max()
            .unwrap_or(0);
        let mut columns = vec![Column::default(); count];
        let mut wide = vec![];
        for row in rows {
            let mut at = 0;
            for cell in &mut row.cells {
                let (min, max) = self.extent_of(&cell.children);
                let around = cell.style.padding.horizontal() + cell.style.border.horizontal();
                let width = cell.style.width.take();
                if cell.span == 1 {
                    let column = &mut columns[at];
                    column.min = column.min.max(min + around);
                    column.max = column.max.max(max + around);
                    column.width = column.width.or(width);
                } else {
                    wide.push((at..at + cell.span, min + around, max + around));
                }
                at += cell.span;
            }
            if at < count {
                row.cells.push(Cell::empty(count - at));
            }
        }
        for (range, min, max) in wide {
            let covered = &mut columns[range];
            let have = covered
                .iter()
                .fold((0., 0.), |(a, b), c| (a + c.min, b + c.max));
            if let Some(last) = covered.last_mut() {
                last.min += (min - have.0).max(0.);
                last.max += (max - have.1).max(0.);
            }
        }
        for column in &mut columns {
            // One long word, such as a web address, must not push the other columns out.
            column.min = column.min.min(160.);
            column.max = column.max.max(column.min);
        }
        columns
    }

    fn look(&self, element: &Element, context: &Context, cell: Option<(f32, bool)>) -> Look {
        let look = look::look(element, context, cell);
        if look.coloured && look.display != Display::Hidden {
            self.coloured.set(true);
        }
        look
    }

    /// The narrowest and the widest these blocks want to be.
    fn extent_of(&self, blocks: &[Block]) -> (f32, f32) {
        blocks
            .iter()
            .map(|block| match block {
                Block::Text(text) => self.extent_of_text(text),
                Block::Flow(_, items) => items.iter().fold((0_f32, 0.), |(min, max), item| {
                    let (item_min, item_max) = match item {
                        Inline::Text(text) => self.extent_of_text(text),
                        Inline::Box(container) => self.extent_of_container(container),
                    };
                    (min.max(item_min), max + item_max)
                }),
                Block::Container(container) => self.extent_of_container(container),
                Block::Table(table) => {
                    let gaps = table.spacing * (table.columns.len() + 1) as f32;
                    let sum =
                        |size: fn(&Column) -> f32| table.columns.iter().map(size).sum::<f32>();
                    within(
                        &table.style,
                        (sum(|c| c.min) + gaps, sum(Column::wanted) + gaps),
                    )
                }
                Block::Rule(_) => (0., 0.),
            })
            .fold((0., 0.), |(min, max), (a, b)| {
                (f32::max(min, a), f32::max(max, b))
            })
    }

    fn extent_of_container(&self, container: &Container) -> (f32, f32) {
        let (min, max) = self.extent_of(&container.children);
        let marker = container.marker.as_ref().map_or(0., |_| MARKER_WIDTH);
        within(&container.style, (min + marker, max + marker))
    }

    fn extent_of_text(&self, text: &Text) -> (f32, f32) {
        let (mut min, mut max, mut word, mut line) = (0_f32, 0_f32, 0., 0.);
        let mut start = 0;
        for (len, style) in &text.spans {
            let mut style = style.clone();
            style.size = text.size;
            for piece in text.text[start..start + len].split_inclusive([' ', '\n']) {
                let width = (self.measure)(piece.trim_end_matches([' ', '\n']), &style);
                word += width;
                line += width;
                min = min.max(word);
                max = max.max(line);
                if piece.ends_with('\n') {
                    (word, line) = (0., 0.);
                } else if piece.ends_with(' ') {
                    word = 0.;
                    line += (self.measure)(" ", &style);
                }
            }
            start += len;
        }
        // Rounded up, or the last word could wrap.
        (min.ceil() + 1., max.ceil() + 1.)
    }
}

impl Cell {
    fn empty(span: usize) -> Self {
        Self {
            style: BoxStyle::default(),
            valign: Valign::Top,
            span,
            children: vec![],
        }
    }
}

/// Puts a box's own sizes around those of what is in it.
fn within(style: &BoxStyle, (min, max): (f32, f32)) -> (f32, f32) {
    let around = style.padding.horizontal() + style.border.horizontal();
    let (mut min, mut max) = (min + around, max + around);
    if let Some(Length::Px(width)) = style.width {
        max = width;
    }
    if let Some(width) = style.max_width {
        max = max.min(width);
    }
    min = min.min(max);
    let margin = style.margin.horizontal();
    (min + margin, max + margin)
}

/// Only what opens in a browser or a mail app, so not `javascript:` or `file:`.
fn link(href: &str) -> Option<SharedString> {
    let href = href.trim();
    let scheme = href.split_once(':')?.0.to_ascii_lowercase();
    matches!(scheme.as_str(), "http" | "https" | "mailto").then(|| href.to_owned().into())
}

fn marker(context: &Context) -> Option<Text> {
    let mut list = context.list.as_ref()?.borrow_mut();
    let label = match &mut list.number {
        Some(number) => {
            let label = format!("{number}.");
            *number = number.saturating_add(1);
            label
        }
        None => "•".to_owned(),
    };
    list.marked.then(|| Text {
        spans: vec![(label.len(), context.text.clone())],
        text: label.into(),
        size: context.text.size,
        line_height: context.line_height,
        align: Align::Right,
    })
}

#[cfg(test)]
mod tests {
    use gpui::rgb;

    use super::*;

    fn read(html: &str) -> Document {
        // Every character is 10 pixels wide.
        parse(html, &|text, _| text.chars().count() as f32 * 10.).unwrap()
    }

    /// The text of each block in order, with the parts of a row joined by `|`.
    fn lines(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .flat_map(|block| match block {
                Block::Text(text) => vec![text.text.to_string()],
                Block::Flow(_, items) => {
                    let items = items.iter().map(|item| match item {
                        Inline::Text(text) => text.text.to_string(),
                        Inline::Box(container) => {
                            format!("[{}]", lines(&container.children).join("/"))
                        }
                    });
                    vec![items.collect::<Vec<_>>().join("|")]
                }
                Block::Container(container) => {
                    let mut lines = lines(&container.children);
                    if let Some(marker) = &container.marker {
                        lines[0] = format!("{} {}", marker.text, lines[0]);
                    }
                    lines
                }
                Block::Table(table) => {
                    let cell = |cell: &Cell| lines(&cell.children).join("/");
                    let row = |row: &Row| row.cells.iter().map(cell).collect::<Vec<_>>().join("|");
                    table.rows.iter().map(row).collect()
                }
                Block::Rule(_) => vec!["---".to_owned()],
            })
            .collect()
    }

    fn lines_of(html: &str) -> Vec<String> {
        lines(&read(html).blocks)
    }

    fn first_text(blocks: &[Block]) -> &Text {
        blocks
            .iter()
            .find_map(|block| match block {
                Block::Text(text) => Some(text),
                Block::Container(container) => Some(first_text(&container.children)),
                Block::Table(table) => Some(first_text(&table.rows[0].cells[0].children)),
                _ => None,
            })
            .unwrap()
    }

    fn table(document: &Document) -> &Table {
        match &document.blocks[0] {
            Block::Table(table) => table,
            other => panic!("not a table: {other:?}"),
        }
    }

    #[test]
    fn spaces_and_line_breaks_work_as_in_a_browser() {
        assert_eq!(
            lines_of("<p>Dear\n   <b>Ada</b> ,</p>\n\n<div>One<br>Two<br></div>Three"),
            ["Dear Ada ,", "One\nTwo", "Three"]
        );
        assert_eq!(
            lines_of("<div>a</div><div><br></div><div>b</div>"),
            ["a", " ", "b"]
        );
        assert_eq!(lines_of("<pre>a\n  b</pre>"), ["a\n  b"]);
        assert_eq!(lines_of("Tom &amp; Ann caf&eacute;"), ["Tom & Ann café"]);
    }

    #[test]
    fn what_is_not_for_reading_is_left_out() {
        assert_eq!(
            lines_of(
                "<head><title>No</title><style>p{color:red}</style></head><script>no()</script>
                 <div style='display:none'>preview</div><div style='max-height:0'>no</div>
                 <span style='font-size:0'>no</span><!--[if mso]>no<![endif]--><p>Yes</p>
                 <form><input value=no><textarea>no</textarea></form>"
            ),
            ["Yes"]
        );
        for empty in [
            "",
            "<p> </p>",
            "<img src='https://t.example/p.gif' width=1 alt=x>",
        ] {
            assert_eq!(parse(empty, &|_, _| 1.), None, "{empty}");
        }
    }

    #[test]
    fn images_give_way_to_their_alt_text() {
        assert_eq!(
            lines_of("<p><img src='https://a.example/l.png' alt='Acme' width=80> news</p>"),
            ["Acme news"]
        );
    }

    #[test]
    fn lists_count_their_items() {
        assert_eq!(
            lines_of(
                "<ol start=3><li>a<ul><li>b</ul><li>c</ol><ul style='list-style:none'><li>d</ul>"
            ),
            ["3. a", "• b", "4. c", "d"]
        );
    }

    #[test]
    fn rules_in_a_style_element_apply() {
        let document = read(
            "<style>.big { font-size: 20px; color: #ff0000 } p { font-weight: bold }
             @media (max-width: 600px) { .big { font-size: 50px } }</style><p class=big>Hi</p>",
        );
        let text = first_text(&document.blocks);
        let style = &text.spans[0].1;
        assert_eq!((text.size, style.weight), (20., 700.));
        assert_eq!(style.color, Some(rgb(0xff0000).into()));
        assert!(document.coloured);
        assert!(!read("<p>Hi <a href='https://a.example'>there</a></p>").coloured);
    }

    #[test]
    fn only_web_and_mail_links_open() {
        let document = read(
            "<a href='https://a.example/?a=1&amp;b=2'>a</a> <a href='mailto:b@example.com'>b</a>
             <a href='javascript:alert(1)'>c</a> <a href='file:///etc/passwd'>d</a>",
        );
        let links: Vec<_> = first_text(&document.blocks)
            .spans
            .iter()
            .filter_map(|(_, style)| style.link.clone())
            .collect();
        assert_eq!(
            links,
            ["https://a.example/?a=1&b=2", "mailto:b@example.com"]
        );
    }

    #[test]
    fn a_link_with_padding_and_a_colour_is_a_button() {
        let document = read(
            "<p align=center>Now <a href='https://a.example' style='padding:8px 16px;
             background:#000;color:#fff;display:inline-block'>Buy</a></p>",
        );
        assert_eq!(lines(&document.blocks), ["Now |[Buy]"]);
        let Block::Container(paragraph) = &document.blocks[0] else {
            panic!("no paragraph");
        };
        let Block::Flow(Align::Center, items) = &paragraph.children[0] else {
            panic!("no centred line");
        };
        let Inline::Box(button) = &items[1] else {
            panic!("no button");
        };
        assert_eq!(button.link.as_deref(), Some("https://a.example"));
        assert_eq!(first_text(&button.children).spans[0].1.link, None);
        assert_eq!(button.style.padding.left, 16.);
    }

    #[test]
    fn columns_are_as_wide_as_their_widest_cell() {
        let document =
            read("<table cellpadding=0 cellspacing=0><tr><td>a<td>bb cc<tr><td>aaa<td>b</table>");
        let columns = &table(&document).columns;
        // One pixel more, so that rounding cannot make the text wrap.
        assert_eq!((columns[0].min, columns[0].max), (31., 31.));
        assert_eq!((columns[1].min, columns[1].max), (21., 51.));
    }

    #[test]
    fn cells_can_cover_several_rows_and_columns() {
        let document =
            read("<table><tr><td rowspan=2>a<td>b<td>c<tr><td colspan=2>d<tr><td>e</table>");
        assert_eq!(lines(&document.blocks), ["a|b|c", "|d", "e|"]);
        for row in &table(&document).rows {
            assert_eq!(row.cells.iter().map(|cell| cell.span).sum::<usize>(), 3);
        }
    }

    #[test]
    fn the_align_attribute_moves_a_table_but_not_the_text_in_it() {
        let document = read("<td><center><table width=300><td>a</table></center>");
        let table = table(&document);
        assert_eq!(table.style.position, Align::Center);
        assert_eq!(
            first_text(&table.rows[0].cells[0].children).align,
            Align::Left
        );

        let css = read("<div style='text-align:center'><table><td>a</table></div>");
        assert_eq!(first_text(&css.blocks).align, Align::Center);
    }

    #[test]
    fn the_larger_margin_counts_between_two_blocks() {
        let document = read(
            "<p style='margin:10px 0'>a</p><p style='margin:30px 0'>b</p><p style='margin:5px'>c</p>",
        );
        let mut blocks = document.blocks;
        let margins: Vec<_> = blocks
            .iter_mut()
            .filter_map(box_style)
            .map(|style| (style.margin.top, style.margin.bottom))
            .collect();
        assert_eq!(margins, [(0., 10.), (20., 30.), (0., 0.)]);
    }

    #[test]
    fn broken_and_hostile_html_is_survived() {
        assert_eq!(lines_of("<b>a<i>b</b>c</i><td>d</p>")[0], "abcd");
        for size in ["999999999999px", "-50px", "1e99px", "NaN", "%", "calc(("] {
            read(&format!(
                "<table width='{size}' cellpadding='{size}'><td colspan=99999999 rowspan=-1
                 style='width:{size};padding:{size};font:{size};margin:{size}'>a</table>"
            ));
        }
        // As small a stack as macOS gives GPUI's background threads.
        let deep = std::thread::Builder::new().stack_size(512 * 1024);
        let deep = deep.spawn(|| {
            for tag in ["div", "b", "blockquote", "table><tr><td", "ul><li"] {
                let html = format!("{}deep", format!("<{tag}>").repeat(3000));
                assert!(lines_of(&html).concat().contains("deep"), "{tag}");
                let html = format!("<style>b{{color:red}}</style>{html}");
                assert!(
                    lines_of(&html).concat().contains("deep"),
                    "{tag} with rules"
                );
            }
        });
        deep.unwrap().join().unwrap();
        assert_eq!(parse(&"<p>a</p>".repeat(20_000), &|_, _| 1.), None);
    }
}
