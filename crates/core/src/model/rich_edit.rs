//! Editing rules for `RichDoc`, kept in core so they are tested without a window.
//!
//! Positions are byte offsets into `plain_text`: the blocks' text joined by `\n`. So the
//! newline between two blocks is one byte, and a range across it spans both blocks.

use std::ops::{Range, RangeInclusive};

use super::{Block, BlockKind, BlockRole, Marks, RichDoc, Run};

/// How inserted text looks: the marks and link of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunStyle {
    pub marks: Marks,
    pub link: Option<String>,
}

impl RichDoc {
    pub fn plain_text(&self) -> String {
        let texts: Vec<String> = self.blocks.iter().map(Block::text).collect();
        texts.join("\n")
    }

    pub fn len(&self) -> usize {
        let text: usize = self.blocks.iter().map(Block::len).sum();
        text + self.blocks.len().saturating_sub(1)
    }

    /// The offset where block `index` starts.
    pub fn block_start(&self, index: usize) -> usize {
        self.blocks[..index].iter().map(|b| b.len() + 1).sum()
    }

    /// The block holding `offset`, and the offset inside it. The newline after a block
    /// belongs to its end.
    pub fn locate(&self, offset: usize) -> (usize, usize) {
        let mut start = 0;
        for (index, block) in self.blocks.iter().enumerate() {
            if offset <= start + block.len() || index + 1 == self.blocks.len() {
                return (index, offset.saturating_sub(start).min(block.len()));
            }
            start += block.len() + 1;
        }
        (0, 0)
    }

    /// The blocks a range touches.
    pub fn blocks_in(&self, range: &Range<usize>) -> RangeInclusive<usize> {
        self.locate(range.start).0..=self.locate(range.end).0
    }

    /// Puts `text` over `range` in `style`. Each `\n` starts a new block that continues the
    /// one it splits, except that a heading continues as a paragraph.
    pub fn replace(&mut self, range: Range<usize>, text: &str, style: &RunStyle) {
        self.ensure_block();
        let (first, start) = self.locate(range.start);
        let (last, end) = self.locate(range.end);
        let (mut head, _) = split_runs(&self.blocks[first].runs, start);
        let (_, tail) = split_runs(&self.blocks[last].runs, end);
        self.blocks.drain(first + 1..=last);

        let mut lines = text.split('\n');
        head.push(styled(lines.next().unwrap_or_default(), style));
        self.blocks[first].runs = head;
        let mut current = first;
        for line in lines {
            let before = &self.blocks[current];
            let block = Block {
                kind: continuation(before.kind),
                runs: vec![styled(line, style)],
                role: before.role,
            };
            current += 1;
            self.blocks.insert(current, block);
        }
        self.blocks[current].runs.extend(tail);
        for block in &mut self.blocks[first..=current] {
            normalize(&mut block.runs);
        }
    }

    /// Adds an empty block before `index`, as Enter does at the start of a block. A heading
    /// stays where it is and the new block above it is a paragraph. Above a signature or
    /// a quote, the new block belongs to the message.
    pub fn insert_block_before(&mut self, index: usize) {
        self.ensure_block();
        let next = &self.blocks[index];
        let above = index.checked_sub(1).map(|above| self.blocks[above].role);
        let block = Block {
            kind: continuation(next.kind),
            runs: Vec::new(),
            role: if above == Some(next.role) {
                next.role
            } else {
                BlockRole::Written
            },
        };
        self.blocks.insert(index, block);
    }

    /// The style to type with at `offset`: the marks of the text before it, and its link only
    /// when the text after has the same one, so typing after a link does not extend it.
    pub fn typing_style(&self, offset: usize) -> RunStyle {
        let Some(block) = self.blocks.get(self.locate(offset).0) else {
            return RunStyle::default();
        };
        let (_, at) = self.locate(offset);
        let before = block.run_at(at, true);
        let after = block.run_at(at, false);
        RunStyle {
            marks: before.map(|r| r.marks).unwrap_or_default(),
            link: match (before, after) {
                (Some(b), Some(a)) if b.link == a.link => b.link.clone(),
                _ => None,
            },
        }
    }

    /// Whether every character in `range` has `mark`. False for an empty range.
    pub fn has_mark(&self, range: &Range<usize>, mark: Marks) -> bool {
        let mut any = false;
        let mut all = true;
        self.each_run_in(range, |run| {
            any = true;
            all &= run.marks.contains(mark);
        });
        any && all
    }

    /// Whether any character in `range` is part of a link.
    pub fn has_link(&self, range: &Range<usize>) -> bool {
        let mut any = false;
        self.each_run_in(range, |run| any |= run.link.is_some());
        any
    }

    /// Adds `mark` to the whole range, or removes it if the whole range already has it.
    pub fn toggle_mark(&mut self, range: &Range<usize>, mark: Marks) {
        let add = !self.has_mark(range, mark);
        self.restyle(range, |run| {
            run.marks = if add {
                run.marks.with(mark)
            } else {
                run.marks.without(mark)
            };
        });
    }

    pub fn set_link(&mut self, range: &Range<usize>, link: Option<&str>) {
        self.restyle(range, |run| run.link = link.map(str::to_owned));
    }

    /// Takes every mark and link off the range.
    pub fn clear_formatting(&mut self, range: &Range<usize>) {
        self.restyle(range, |run| {
            run.marks = Marks::NONE;
            run.link = None;
        });
    }

    /// The whole linked text around `offset` and where it points, if `offset` is inside or
    /// at either end of a link.
    pub fn link_at(&self, offset: usize) -> Option<(Range<usize>, String)> {
        let (index, at) = self.locate(offset);
        let block = self.blocks.get(index)?;
        let base = self.block_start(index);
        let mut spans = Vec::with_capacity(block.runs.len());
        let mut start = 0;
        for run in &block.runs {
            spans.push((start..start + run.text.len(), run.link.as_deref()));
            start += run.text.len();
        }
        let hit = spans
            .iter()
            .position(|(r, link)| link.is_some() && r.start < at && at <= r.end)
            .or_else(|| {
                spans
                    .iter()
                    .position(|(r, link)| link.is_some() && r.start == at)
            })?;
        let link = spans[hit].1;
        let mut first = hit;
        while first > 0 && spans[first - 1].1 == link {
            first -= 1;
        }
        let mut last = hit;
        while last + 1 < spans.len() && spans[last + 1].1 == link {
            last += 1;
        }
        let range = base + spans[first].0.start..base + spans[last].0.end;
        Some((range, link?.to_owned()))
    }

    pub fn set_kind(&mut self, blocks: RangeInclusive<usize>, kind: BlockKind) {
        self.ensure_block();
        for block in &mut self.blocks[blocks] {
            block.kind = kind;
        }
    }

    fn ensure_block(&mut self) {
        if self.blocks.is_empty() {
            self.blocks.push(Block::empty());
        }
    }

    fn each_run_in(&self, range: &Range<usize>, mut f: impl FnMut(&Run)) {
        if self.blocks.is_empty() {
            return;
        }
        for index in self.blocks_in(range) {
            let (from, to) = self.local_range(index, range);
            let mut start = 0;
            for run in &self.blocks[index].runs {
                let end = start + run.text.len();
                if start < to && end > from {
                    f(run);
                }
                start = end;
            }
        }
    }

    fn restyle(&mut self, range: &Range<usize>, mut f: impl FnMut(&mut Run)) {
        if self.blocks.is_empty() {
            return;
        }
        for index in self.blocks_in(range) {
            let (from, to) = self.local_range(index, range);
            if from == to {
                continue;
            }
            let runs = &self.blocks[index].runs;
            let (head, rest) = split_runs(runs, from);
            let (mut middle, tail) = split_runs(&rest, to - from);
            middle.iter_mut().for_each(&mut f);
            let mut runs = head;
            runs.extend(middle);
            runs.extend(tail);
            normalize(&mut runs);
            self.blocks[index].runs = runs;
        }
    }

    fn local_range(&self, index: usize, range: &Range<usize>) -> (usize, usize) {
        let (first, start) = self.locate(range.start);
        let (last, end) = self.locate(range.end);
        let from = if index == first { start } else { 0 };
        let to = if index == last {
            end
        } else {
            self.blocks[index].len()
        };
        (from, to)
    }
}

impl Block {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }

    pub fn len(&self) -> usize {
        self.runs.iter().map(|r| r.text.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // The run holding the character before `at`, or after it.
    fn run_at(&self, at: usize, before: bool) -> Option<&Run> {
        let mut start = 0;
        for run in &self.runs {
            let end = start + run.text.len();
            let inside = if before {
                start < at && at <= end
            } else {
                start <= at && at < end
            };
            if inside {
                return Some(run);
            }
            start = end;
        }
        None
    }
}

/// Whether `text` is a web or mail address a link may point to. Other schemes, such as
/// `javascript:`, are never made into links.
pub fn is_link_target(text: &str) -> bool {
    let rest = ["https://", "http://", "mailto:"]
        .iter()
        .find_map(|scheme| {
            text.get(..scheme.len())
                .filter(|start| start.eq_ignore_ascii_case(scheme))
                .map(|_| &text[scheme.len()..])
        });
    rest.is_some_and(|rest| !rest.is_empty() && !text.chars().any(char::is_whitespace))
}

fn continuation(kind: BlockKind) -> BlockKind {
    match kind {
        BlockKind::Heading1 | BlockKind::Heading2 => BlockKind::Paragraph,
        other => other,
    }
}

fn styled(text: &str, style: &RunStyle) -> Run {
    Run {
        text: text.to_owned(),
        marks: style.marks,
        link: style.link.clone(),
    }
}

fn split_runs(runs: &[Run], at: usize) -> (Vec<Run>, Vec<Run>) {
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    let mut start = 0;
    for run in runs {
        let end = start + run.text.len();
        if end <= at {
            head.push(run.clone());
        } else if start >= at {
            tail.push(run.clone());
        } else {
            let (left, right) = run.text.split_at(at - start);
            head.push(Run {
                text: left.to_owned(),
                ..run.clone()
            });
            tail.push(Run {
                text: right.to_owned(),
                ..run.clone()
            });
        }
        start = end;
    }
    (head, tail)
}

fn normalize(runs: &mut Vec<Run>) {
    runs.retain(|r| !r.text.is_empty());
    let mut merged: Vec<Run> = Vec::with_capacity(runs.len());
    for run in runs.drain(..) {
        match merged.last_mut() {
            Some(last) if last.marks == run.marks && last.link == run.link => {
                last.text.push_str(&run.text);
            }
            _ => merged.push(run),
        }
    }
    *runs = merged;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> RichDoc {
        RichDoc::from_plain_text(text)
    }

    fn bold() -> RunStyle {
        RunStyle {
            marks: Marks::BOLD,
            link: None,
        }
    }

    fn kinds(doc: &RichDoc) -> Vec<BlockKind> {
        doc.blocks.iter().map(|b| b.kind).collect()
    }

    #[test]
    fn offsets_count_one_byte_between_blocks() {
        let doc = doc("ab\ncd");
        assert_eq!(doc.plain_text(), "ab\ncd");
        assert_eq!(doc.len(), 5);
        assert_eq!(doc.locate(2), (0, 2));
        assert_eq!(doc.locate(3), (1, 0));
        assert_eq!(doc.locate(99), (1, 2));
        assert_eq!(doc.block_start(1), 3);
    }

    #[test]
    fn typing_into_an_empty_doc_makes_its_first_paragraph() {
        let mut doc = RichDoc::default();
        doc.replace(0..0, "Hi", &RunStyle::default());
        assert_eq!(doc, RichDoc::from_plain_text("Hi"));
    }

    #[test]
    fn a_newline_splits_and_deleting_it_merges() {
        let mut doc = doc("hello world");
        doc.replace(5..6, "\n", &RunStyle::default());
        assert_eq!(doc.plain_text(), "hello\nworld");
        doc.replace(5..6, "", &RunStyle::default());
        assert_eq!(doc, RichDoc::from_plain_text("helloworld"));
    }

    #[test]
    fn splitting_and_merging_keep_marks_and_links_on_their_text() {
        let link = Some("https://example.com");
        let run = |text: &str, marks, link: Option<&str>| Run {
            text: text.to_owned(),
            marks,
            link: link.map(str::to_owned),
        };
        let mut doc = doc("read the docs now");
        doc.toggle_mark(&(5..13), Marks::BOLD);
        doc.set_link(&(9..13), link);
        let whole = doc.clone();

        // Enter in the middle of the link.
        doc.replace(11..11, "\n", &doc.typing_style(11));
        let runs: Vec<_> = doc.blocks.iter().map(|b| b.runs.clone()).collect();
        assert_eq!(
            runs,
            [
                vec![
                    run("read ", Marks::NONE, None),
                    run("the ", Marks::BOLD, None),
                    run("do", Marks::BOLD, link),
                ],
                vec![run("cs", Marks::BOLD, link), run(" now", Marks::NONE, None),],
            ]
        );
        doc.replace(11..12, "", &RunStyle::default());
        assert_eq!(doc, whole);

        // From inside the bold text of one block into the italic text of the next.
        let end = doc.len();
        doc.replace(end..end, "\nor ask", &RunStyle::default());
        doc.toggle_mark(&(end + 4..end + 7), Marks::ITALIC);
        doc.replace(7..end + 5, "", &RunStyle::default());
        assert_eq!(
            doc.blocks[0].runs,
            [
                run("read ", Marks::NONE, None),
                run("th", Marks::BOLD, None),
                run("sk", Marks::ITALIC, None),
            ]
        );
        assert_eq!(doc.blocks.len(), 1);
    }

    #[test]
    fn a_split_heading_continues_as_a_paragraph_and_a_list_as_a_list() {
        let mut doc = doc("Title\nitem");
        doc.set_kind(0..=0, BlockKind::Heading1);
        let item = BlockKind::ListItem {
            ordered: false,
            depth: 1,
        };
        doc.set_kind(1..=1, item);
        doc.replace(5..5, "\n", &RunStyle::default());
        let end = doc.len();
        doc.replace(end..end, "\nnext", &RunStyle::default());
        assert_eq!(doc.plain_text(), "Title\n\nitem\nnext");
        assert_eq!(
            kinds(&doc),
            [BlockKind::Heading1, BlockKind::Paragraph, item, item]
        );
    }

    #[test]
    fn enter_at_the_start_of_a_heading_adds_a_paragraph_above() {
        let mut doc = doc("Title");
        doc.set_kind(0..=0, BlockKind::Heading2);
        doc.insert_block_before(0);
        assert_eq!(doc.plain_text(), "\nTitle");
        assert_eq!(kinds(&doc), [BlockKind::Paragraph, BlockKind::Heading2]);
    }

    #[test]
    fn enter_above_a_signature_adds_a_line_to_the_message() {
        let mut doc = doc("Hi");
        doc.set_signature(Some(&RichDoc::from_plain_text("Sam\nExample Ltd")));
        doc.insert_block_before(2);
        doc.insert_block_before(1);
        let signature = |b: &Block| b.role == BlockRole::Signature;
        let signature: Vec<_> = doc.blocks.iter().map(signature).collect();
        assert_eq!(doc.plain_text(), "Hi\n\nSam\n\nExample Ltd");
        assert_eq!(signature, [false, false, true, true, true]);
    }

    #[test]
    fn deleting_across_blocks_keeps_the_first_kind() {
        let mut doc = doc("one\ntwo\nthree");
        doc.set_kind(0..=0, BlockKind::Quote);
        doc.replace(2..9, "", &RunStyle::default());
        assert_eq!(doc.plain_text(), "onhree");
        assert_eq!(kinds(&doc), [BlockKind::Quote]);
    }

    #[test]
    fn inserted_text_takes_the_given_style_and_neighbours_merge() {
        let mut doc = doc("ad");
        doc.replace(1..1, "bc", &bold());
        assert_eq!(doc.blocks[0].runs.len(), 3);
        doc.toggle_mark(&(0..4), Marks::BOLD);
        assert_eq!(
            doc.blocks[0].runs,
            [Run {
                text: "abcd".to_owned(),
                marks: Marks::BOLD,
                link: None,
            }]
        );
    }

    #[test]
    fn toggling_adds_unless_the_whole_range_has_the_mark() {
        let mut doc = doc("abcd\nef");
        doc.toggle_mark(&(1..3), Marks::ITALIC);
        assert!(doc.has_mark(&(1..3), Marks::ITALIC));
        assert!(!doc.has_mark(&(0..3), Marks::ITALIC));
        doc.toggle_mark(&(0..6), Marks::ITALIC);
        assert!(doc.has_mark(&(0..6), Marks::ITALIC));
        assert!(!doc.has_mark(&(0..7), Marks::ITALIC));
        doc.toggle_mark(&(0..6), Marks::ITALIC);
        assert!(!doc.has_mark(&(1..2), Marks::ITALIC));
        assert!(!doc.has_mark(&(2..2), Marks::ITALIC));
    }

    #[test]
    fn typing_continues_marks_but_not_past_the_end_of_a_link() {
        let mut doc = doc("see here now");
        doc.toggle_mark(&(4..8), Marks::BOLD);
        doc.set_link(&(4..8), Some("https://example.com"));
        let inside = doc.typing_style(6);
        assert_eq!(inside.link.as_deref(), Some("https://example.com"));
        let after = doc.typing_style(8);
        assert_eq!((after.marks, after.link), (Marks::BOLD, None));
        assert_eq!(doc.typing_style(0), RunStyle::default());
    }

    #[test]
    fn a_link_is_found_from_anywhere_in_it() {
        let mut doc = doc("x\nsee here now");
        doc.set_link(&(6..10), Some("https://example.com"));
        doc.toggle_mark(&(6..8), Marks::BOLD);
        let expected = Some((6..10, "https://example.com".to_owned()));
        for offset in [6, 8, 10] {
            assert_eq!(doc.link_at(offset), expected, "at {offset}");
        }
        assert_eq!(doc.link_at(4), None);
        assert_eq!(doc.link_at(12), None);
    }

    #[test]
    fn only_web_and_mail_addresses_are_link_targets() {
        assert!(is_link_target("https://example.com/a?b=c"));
        assert!(is_link_target("MAILTO:ana@example.com"));
        assert!(!is_link_target("https://"));
        assert!(!is_link_target("javascript:alert(1)"));
        assert!(!is_link_target("https://example.com and more"));
        let mut doc = doc("ab\ncd");
        doc.set_link(&(4..5), Some("https://example.com"));
        assert!(doc.has_link(&(1..5)));
        assert!(!doc.has_link(&(0..4)));
    }

    #[test]
    fn clearing_formatting_removes_marks_and_links() {
        let mut doc = doc("abc");
        doc.toggle_mark(&(0..3), Marks::UNDERLINE);
        doc.set_link(&(0..2), Some("https://example.com"));
        doc.clear_formatting(&(0..3));
        assert_eq!(doc, RichDoc::from_plain_text("abc"));
    }
}
