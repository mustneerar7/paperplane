//! Writes a `RichDoc` as the two parts of a sent message: HTML, and plain text for readers
//! and filters that skip the HTML.
//!
//! A block is one line the user typed, so neither part adds space between blocks, except
//! above a heading or the signature. An empty paragraph is the blank line the user sees in
//! the editor.

use super::{Block, BlockKind, BlockRole, MAX_LIST_DEPTH, Marks, RichDoc, Run, is_link_target};

const BODY_STYLE: &str = "font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,\
    Helvetica,Arial,sans-serif;font-size:14px;line-height:1.4";
const H1_STYLE: &str = "margin:12px 0 0;font-size:20px;font-weight:600";
const H2_STYLE: &str = "margin:12px 0 0;font-size:16px;font-weight:600";
const LIST_STYLE: &str = "margin:0;padding-left:24px";
const SIGNATURE_STYLE: &str = "margin-top:12px";
const QUOTE_STYLE: &str = "margin:0;padding-left:12px;border-left:3px solid #ccc";

/// The longest line of plain text, counting the space that marks a wrapped line.
const LINE_LENGTH: usize = 78;
const SIGNATURE_DELIMITER: &str = "-- ";

impl RichDoc {
    /// The `text/html` part. All styles are inline, since many clients drop `<style>`.
    pub fn to_html(&self) -> String {
        let mut html = Html {
            out: format!("<div style=\"{BODY_STYLE}\">\n"),
            ..Html::default()
        };
        for part in self.parts() {
            let signature = is_signature(part);
            if signature {
                html.out.push_str(&format!(
                    "<div data-paperplane-signature style=\"{SIGNATURE_STYLE}\">\n"
                ));
            }
            for block in part {
                html.block(block);
            }
            html.close();
            if signature {
                html.out.push_str("</div>\n");
            }
        }
        html.out.push_str("</div>\n");
        html.out
    }

    /// The `text/plain; format=flowed` part (RFC 3676): a line ending in a space continues on
    /// the next one, so readers can wrap paragraphs to their own width.
    pub fn to_flowed_text(&self) -> String {
        let mut lines = Vec::new();
        for part in self.parts() {
            if is_signature(part) {
                lines.push(SIGNATURE_DELIMITER.to_owned());
            }
            let mut counter = ListCounter::default();
            for block in part {
                let number = counter.next(block.kind);
                let text = text_with_links(block);
                match block.kind {
                    BlockKind::Paragraph => flow(&mut lines, false, "", &text),
                    BlockKind::Heading1 | BlockKind::Heading2 => {
                        let needs_gap = lines
                            .last()
                            .is_some_and(|line| !line.is_empty() && line != SIGNATURE_DELIMITER);
                        if needs_gap {
                            lines.push(String::new());
                        }
                        flow(&mut lines, false, "", &text);
                    }
                    BlockKind::ListItem { ordered, depth } => {
                        let indent = "  ".repeat(usize::from(depth.min(MAX_LIST_DEPTH)));
                        let marker = if ordered {
                            format!("{indent}{number}. ")
                        } else {
                            format!("{indent}- ")
                        };
                        flow(&mut lines, false, &marker, &text);
                    }
                    BlockKind::Quote => flow(&mut lines, true, "", &text),
                }
            }
        }
        lines.into_iter().map(|line| line + "\n").collect()
    }

    /// The message, its signature and the quote, each on its own.
    fn parts(&self) -> impl Iterator<Item = &[Block]> {
        self.blocks.chunk_by(|a, b| a.role == b.role)
    }
}

/// Numbers list items in document order. Anything but a deeper item between two items of a
/// numbered list starts it over.
#[derive(Debug, Clone, Default)]
pub struct ListCounter([u32; MAX_LIST_DEPTH as usize + 1]);

impl ListCounter {
    /// The number of the next block, or 0 if it is not a numbered list item.
    pub fn next(&mut self, kind: BlockKind) -> u32 {
        let BlockKind::ListItem { ordered, depth } = kind else {
            self.0.fill(0);
            return 0;
        };
        let depth = usize::from(depth.min(MAX_LIST_DEPTH));
        self.0[depth + 1..].fill(0);
        self.0[depth] = if ordered { self.0[depth] + 1 } else { 0 };
        self.0[depth]
    }
}

/// A signature the user has emptied is only blank lines, and gets no delimiter.
fn is_signature(part: &[Block]) -> bool {
    part.iter()
        .any(|block| block.role == BlockRole::Signature && block.has_text())
}

fn link_target(run: &Run) -> Option<&str> {
    run.link.as_deref().filter(|link| is_link_target(link))
}

#[derive(Default)]
struct Html {
    out: String,
    /// The tags of the open lists, outermost first. Each has its last item still open, so a
    /// deeper list goes inside it.
    lists: Vec<&'static str>,
    in_quote: bool,
}

impl Html {
    fn block(&mut self, block: &Block) {
        if let BlockKind::ListItem { ordered, depth } = block.kind {
            self.close_quote();
            self.open_item(ordered, usize::from(depth.min(MAX_LIST_DEPTH)));
            self.content(block, false);
            return;
        }
        self.close_lists(0);
        if block.kind == BlockKind::Quote {
            if !self.in_quote {
                self.out
                    .push_str(&format!("<blockquote style=\"{QUOTE_STYLE}\">\n"));
                self.in_quote = true;
            }
        } else {
            self.close_quote();
        }
        let (tag, style) = match block.kind {
            BlockKind::Heading1 => ("h1", H1_STYLE),
            BlockKind::Heading2 => ("h2", H2_STYLE),
            _ => ("p", "margin:0"),
        };
        self.out.push_str(&format!("<{tag} style=\"{style}\">"));
        self.content(block, tag != "p");
        self.out.push_str(&format!("</{tag}>\n"));
    }

    fn open_item(&mut self, ordered: bool, depth: usize) {
        let tag = if ordered { "ol" } else { "ul" };
        self.close_lists(depth + 1);
        if self.lists.len() > depth {
            if self.lists[depth] == tag {
                self.out.push_str("</li>\n<li>");
                return;
            }
            self.close_lists(depth);
        }
        // A level with no item of its own still needs one to hold the deeper list.
        while self.lists.len() < depth {
            self.open_list("ul", "<li style=\"list-style-type:none\">");
        }
        self.open_list(tag, "<li>");
    }

    fn open_list(&mut self, tag: &'static str, item: &str) {
        if !self.lists.is_empty() {
            self.out.push('\n');
        }
        self.out
            .push_str(&format!("<{tag} style=\"{LIST_STYLE}\">\n{item}"));
        self.lists.push(tag);
    }

    fn close(&mut self) {
        self.close_lists(0);
        self.close_quote();
    }

    fn close_lists(&mut self, keep: usize) {
        while self.lists.len() > keep
            && let Some(tag) = self.lists.pop()
        {
            self.out.push_str(&format!("</li>\n</{tag}>\n"));
        }
    }

    fn close_quote(&mut self) {
        if self.in_quote {
            self.out.push_str("</blockquote>\n");
            self.in_quote = false;
        }
    }

    fn content(&mut self, block: &Block, heading: bool) {
        if block.is_empty() {
            self.out.push_str("<br>");
            return;
        }
        // A space at the start of a block is dropped just like one after another space.
        let mut after_space = true;
        for runs in block.runs.chunk_by(|a, b| link_target(a) == link_target(b)) {
            let link = link_target(&runs[0]);
            if let Some(link) = link {
                self.out.push_str("<a href=\"");
                escape(link, &mut false, &mut self.out);
                self.out.push_str("\">");
            }
            for run in runs {
                self.run(run, heading, &mut after_space);
            }
            if link.is_some() {
                self.out.push_str("</a>");
            }
        }
    }

    fn run(&mut self, run: &Run, heading: bool, after_space: &mut bool) {
        // Plain `strong` inside weight 600 means 900, heavier than the editor shows.
        let strong = if heading {
            "strong style=\"font-weight:700\""
        } else {
            "strong"
        };
        let tags: Vec<&str> = [
            (Marks::BOLD, strong),
            (Marks::ITALIC, "em"),
            (Marks::UNDERLINE, "u"),
            (Marks::STRIKE, "s"),
        ]
        .into_iter()
        .filter(|(mark, _)| run.marks.contains(*mark))
        .map(|(_, tag)| tag)
        .collect();
        for tag in &tags {
            self.out.push_str(&format!("<{tag}>"));
        }
        escape(&run.text, after_space, &mut self.out);
        for tag in tags.iter().rev() {
            let name = tag.split(' ').next().unwrap_or(tag);
            self.out.push_str(&format!("</{name}>"));
        }
    }
}

/// Escapes text for an element or a quoted attribute, and keeps the spaces that HTML would
/// otherwise collapse.
fn escape(text: &str, after_space: &mut bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&nbsp;&nbsp;&nbsp;&nbsp;"),
            ' ' if *after_space => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
        *after_space = c == ' ';
    }
}

/// The block's text with each link's address after it, unless the text is the address.
fn text_with_links(block: &Block) -> String {
    let mut out = String::new();
    for runs in block.runs.chunk_by(|a, b| link_target(a) == link_target(b)) {
        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
        let shown = text.trim();
        match link_target(&runs[0]) {
            Some(link)
                if !shown.is_empty()
                    && shown != link
                    && Some(shown) != link.strip_prefix("mailto:") =>
            {
                let end = text.trim_end();
                out.push_str(&format!("{end} ({link}){}", &text[end.len()..]));
            }
            _ => out.push_str(&text),
        }
    }
    out
}

/// Adds `text` as one paragraph, wrapped so that each line but the last ends in a space.
fn flow(lines: &mut Vec<String>, quote: bool, marker: &str, text: &str) {
    let prefix = |line: &str| match quote {
        true if line.is_empty() => ">",
        true => "> ",
        // Readers take one space off, so text that looks like a quote or an mbox separator
        // is not mistaken for one, and indents stay.
        false if line.starts_with([' ', '>']) || line.starts_with("From ") => " ",
        false => "",
    };
    let mut line = marker.to_owned();
    let mut has_word = false;
    for word in words(text) {
        let length = prefix(&line).len() + line.chars().count() + word.chars().count();
        // A line of only `-- ` would read as the start of the signature.
        if has_word && length > LINE_LENGTH && line.trim_end() != "--" {
            lines.push(format!("{}{line}", prefix(&line)));
            line.clear();
        }
        line.push_str(word);
        has_word = true;
    }
    let line = line.trim_end_matches(' ');
    lines.push(format!("{}{line}", prefix(line)));
}

/// Splits before each word, leaving the spaces on the word before it. Spaces at the start
/// stay with the first word.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let start = rest.find(|c| c != ' ')?;
        let end = rest[start..].find(' ').map_or(rest.len(), |i| start + i);
        let next = rest[end..]
            .find(|c| c != ' ')
            .map_or(rest.len(), |i| end + i);
        let word = &rest[..next];
        rest = &rest[next..];
        Some(word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BULLET: BlockKind = item(false, 0);
    const NUMBER: BlockKind = item(true, 0);

    const fn item(ordered: bool, depth: u8) -> BlockKind {
        BlockKind::ListItem { ordered, depth }
    }

    fn run(text: &str, marks: Marks, link: Option<&str>) -> Run {
        Run {
            text: text.to_owned(),
            marks,
            link: link.map(str::to_owned),
        }
    }

    fn block(kind: BlockKind, text: &str) -> Block {
        Block {
            kind,
            ..Block::paragraph(text)
        }
    }

    fn doc(blocks: impl IntoIterator<Item = Block>) -> RichDoc {
        RichDoc {
            blocks: blocks.into_iter().collect(),
        }
    }

    fn signature(text: &str) -> Block {
        Block {
            role: BlockRole::Signature,
            ..Block::paragraph(text)
        }
    }

    fn runs(runs: impl IntoIterator<Item = Run>) -> Block {
        Block {
            runs: runs.into_iter().collect(),
            ..Block::paragraph("")
        }
    }

    /// The HTML inside the outer `div`.
    fn body(doc: &RichDoc) -> String {
        let html = doc.to_html();
        let inner = html.split_once('\n').unwrap().1;
        inner.strip_suffix("</div>\n").unwrap().to_owned()
    }

    /// Joins wrapped lines back together, as a `format=flowed` reader does.
    fn unflow(text: &str) -> Vec<String> {
        let mut paragraphs = vec![];
        let mut open = false;
        for line in text.lines() {
            let quoted = line.starts_with('>');
            let line = line.strip_prefix('>').unwrap_or(line);
            let line = line.strip_prefix(' ').unwrap_or(line);
            if open {
                let last: &mut String = paragraphs.last_mut().unwrap();
                last.push_str(line);
            } else {
                paragraphs.push(format!("{}{line}", if quoted { "> " } else { "" }));
            }
            open = line.ends_with(' ') && line != SIGNATURE_DELIMITER;
        }
        paragraphs
    }

    fn every_format() -> RichDoc {
        let link = Some("https://example.com/plan?a=1&b=2");
        doc([
            block(BlockKind::Heading1, "Launch plan"),
            Block::paragraph("Hi Ana,"),
            Block::paragraph(""),
            runs([
                run("Please read the ", Marks::NONE, None),
                run("whole ", Marks::NONE, link),
                run("plan", Marks::BOLD, link),
                run(" before ", Marks::NONE, None),
                run("Monday", Marks::BOLD.with(Marks::ITALIC), None),
                run(", ", Marks::NONE, None),
                run("not", Marks::UNDERLINE, None),
                run(" ", Marks::NONE, None),
                run("Friday", Marks::STRIKE, None),
                run(".", Marks::NONE, None),
            ]),
            Block {
                runs: vec![run("Steps", Marks::BOLD, None)],
                ..block(BlockKind::Heading2, "")
            },
            block(NUMBER, "Write"),
            block(item(false, 1), "Draft"),
            block(item(false, 2), "Outline"),
            block(item(false, 1), "Review"),
            block(NUMBER, "Ship"),
            block(BULLET, "Rest"),
            block(BlockKind::Quote, "Is 1 < 2 & 3 > 2?"),
            block(BlockKind::Quote, ""),
            block(BlockKind::Quote, "Yes."),
            Block::paragraph("Thanks"),
            signature("Sam Lee"),
            signature("Example Ltd"),
        ])
    }

    #[test]
    fn every_format_matches_its_golden_files() {
        let doc = every_format();
        assert_eq!(
            doc.to_html(),
            include_str!("../../tests/fixtures/every_format.html")
        );
        // The file has no spaces at the ends of lines, as editors trim them.
        assert_eq!(
            doc.to_flowed_text().replace(" \n", "\n"),
            include_str!("../../tests/fixtures/every_format.txt")
        );
        assert!(doc.to_flowed_text().contains("\n-- \nSam Lee\n"));
    }

    #[test]
    fn unsafe_links_come_out_as_plain_text() {
        let doc = doc([runs([
            run("a", Marks::NONE, Some("javascript:alert(1)")),
            run("b", Marks::NONE, Some("file:///etc/passwd")),
            run("c", Marks::NONE, Some("https://a.example/\"><script>")),
        ])]);
        assert_eq!(
            body(&doc),
            "<p style=\"margin:0\">ab\
             <a href=\"https://a.example/&quot;&gt;&lt;script&gt;\">c</a></p>\n"
        );
        assert_eq!(
            doc.to_flowed_text(),
            "abc (https://a.example/\"><script>)\n"
        );
    }

    #[test]
    fn a_link_shown_as_its_own_address_is_not_repeated() {
        let doc = doc([runs([
            run("https://a.example", Marks::NONE, Some("https://a.example")),
            run(" or ", Marks::NONE, None),
            run("b@example.com", Marks::NONE, Some("mailto:b@example.com")),
            run(" or ", Marks::NONE, None),
            run("here ", Marks::NONE, Some("https://c.example")),
            run("now", Marks::NONE, None),
        ])]);
        assert_eq!(
            doc.to_flowed_text(),
            "https://a.example or b@example.com or here (https://c.example) now\n"
        );
    }

    #[test]
    fn spaces_that_html_would_collapse_are_kept() {
        let doc = doc([runs([
            run("  a ", Marks::NONE, None),
            run(" b", Marks::BOLD, None),
            run("\tc d", Marks::NONE, None),
        ])]);
        assert_eq!(
            body(&doc),
            "<p style=\"margin:0\">&nbsp;&nbsp;a <strong>&nbsp;b</strong>\
             &nbsp;&nbsp;&nbsp;&nbsp;c d</p>\n"
        );
    }

    #[test]
    fn a_list_that_starts_deep_gets_unmarked_levels_around_it() {
        let html = body(&doc([block(item(true, 1), "deep"), block(NUMBER, "top")]));
        let list = |tag: &str| format!("<{tag} style=\"{LIST_STYLE}\">\n");
        assert_eq!(
            html,
            format!(
                "{ul}<li style=\"list-style-type:none\">\n{ol}<li>deep</li>\n</ol>\n</li>\n</ul>\n\
                 {ol}<li>top</li>\n</ol>\n",
                ul = list("ul"),
                ol = list("ol"),
            )
        );
    }

    #[test]
    fn numbers_start_over_after_anything_but_a_deeper_item() {
        let kinds = [
            NUMBER,
            item(true, 1),
            item(true, 1),
            NUMBER,
            item(true, 1),
            BULLET,
            NUMBER,
            BlockKind::Paragraph,
            NUMBER,
            item(true, 9),
        ];
        let mut counter = ListCounter::default();
        let numbers: Vec<u32> = kinds.into_iter().map(|kind| counter.next(kind)).collect();
        assert_eq!(numbers, [1, 1, 2, 2, 1, 0, 1, 0, 1, 1]);
    }

    #[test]
    fn plain_text_reads_back_as_it_was_typed() {
        let typed = "Hi Ana,\n\nSee you  Monday.\n";
        assert_eq!(RichDoc::from_plain_text(typed).to_flowed_text(), typed);
        assert_eq!(RichDoc::default().to_flowed_text(), "");
    }

    #[test]
    fn long_lines_wrap_and_join_back_unchanged() {
        let long = "word  and ".repeat(30) + "end";
        let text = doc([
            Block::paragraph(&long),
            block(BlockKind::Quote, &long),
            block(item(false, 2), &long),
        ])
        .to_flowed_text();
        assert!(text.lines().count() > 9);
        for line in text.lines() {
            assert!(line.chars().count() <= LINE_LENGTH, "{line:?}");
        }
        assert_eq!(
            unflow(&text),
            [long.clone(), format!("> {long}"), format!("    - {long}")]
        );
    }

    #[test]
    fn text_that_looks_like_a_quote_or_a_signature_is_not_one() {
        let long_word = "x".repeat(LINE_LENGTH);
        let text = doc([
            Block::paragraph("> not a quote"),
            Block::paragraph("From here on"),
            Block::paragraph("-- "),
            Block::paragraph(&format!("-- {long_word}")),
        ])
        .to_flowed_text();
        assert_eq!(
            text,
            format!(" > not a quote\n From here on\n--\n-- {long_word}\n")
        );
    }

    #[test]
    fn an_emptied_signature_leaves_no_delimiter() {
        let doc = doc([Block::paragraph("Hi"), signature(" ")]);
        assert_eq!(doc.to_flowed_text(), "Hi\n\n");
        assert!(!doc.to_html().contains("data-paperplane-signature"));
    }
}
