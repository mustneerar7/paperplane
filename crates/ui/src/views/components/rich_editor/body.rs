//! The editor's state with no GPUI in it: the formatted document, its plain text with the
//! selection (step 01's `Editing`), the style for the next typed text, and undo history.
//!
//! Every change goes to both the document and the plain text, so they always agree: the
//! plain text is the blocks joined by `\n`, and both use the same byte offsets.

use std::ops::Range;
use std::time::Instant;

use paperplane_core::{
    Block, BlockKind, BlockRole, MAX_LIST_DEPTH, Marks, RichDoc, RunStyle, is_link_target,
};

use super::Format;
use crate::views::components::text_input::editing::Editing;
use crate::views::components::text_input::history::{EditKind, History};

/// Typed at the start of a paragraph, each turns it into another kind of block.
const TYPED_SHORTCUTS: [(&str, BlockKind); 6] = [
    ("# ", BlockKind::Heading1),
    ("## ", BlockKind::Heading2),
    (
        "- ",
        BlockKind::ListItem {
            ordered: false,
            depth: 0,
        },
    ),
    (
        "* ",
        BlockKind::ListItem {
            ordered: false,
            depth: 0,
        },
    ),
    (
        "1. ",
        BlockKind::ListItem {
            ordered: true,
            depth: 0,
        },
    ),
    ("> ", BlockKind::Quote),
];

#[derive(Debug, Clone)]
struct Snapshot {
    doc: RichDoc,
    selection: Range<usize>,
    reversed: bool,
}

impl Snapshot {
    fn of(doc: &RichDoc, editing: &Editing) -> Self {
        Self {
            doc: doc.clone(),
            selection: editing.selection(),
            reversed: editing.is_reversed(),
        }
    }
}

#[derive(Debug)]
pub(super) struct Body {
    doc: RichDoc,
    editing: Editing,
    /// Set by a mark shortcut with nothing selected, and used by the next typed text.
    pending: Option<RunStyle>,
    history: History<Snapshot>,
}

impl Default for Body {
    fn default() -> Self {
        Self::new(RichDoc::default())
    }
}

impl Body {
    /// Starts with `doc`, the caret at its start and nothing to undo.
    pub(super) fn new(mut doc: RichDoc) -> Self {
        if doc.blocks.is_empty() {
            doc.blocks.push(Block::empty());
        }
        let mut editing = Editing::default();
        editing.reset(doc.plain_text(), 0..0, false);
        Self {
            doc,
            editing,
            pending: None,
            history: History::default(),
        }
    }

    pub(super) fn doc(&self) -> &RichDoc {
        &self.doc
    }

    pub(super) fn editing(&self) -> &Editing {
        &self.editing
    }

    /// Where a click on the empty space goes: the end of the message, above a signature that
    /// is the last thing in it.
    pub(super) fn message_end(&self) -> usize {
        let last = self.doc.blocks.iter().rposition(outside_signature);
        last.map_or(self.doc.len(), |index| {
            self.doc.block_start(index) + self.doc.blocks[index].len()
        })
    }

    /// Changes only the selection, which also ends the current undo step and forgets a
    /// pending style.
    pub(super) fn select_with(&mut self, change: impl FnOnce(&mut Editing)) {
        change(&mut self.editing);
        self.pending = None;
        self.history.end_step();
    }

    /// Types `text` over `range`, or the marked text, or the selection.
    pub(super) fn type_text(&mut self, range: Option<Range<usize>>, text: &str, now: Instant) {
        let target = self.editing.target(range);
        self.record(EditKind::Typing, now);
        let style = self.take_style(&target);
        self.doc.replace(target.clone(), text, &style);
        self.editing.replace(Some(target), text);
        if text == " " {
            self.apply_typed_shortcut(now);
        }
    }

    /// Like `type_text`, for text an input method is still composing.
    pub(super) fn mark_text(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
        now: Instant,
    ) {
        let target = self.editing.target(range);
        self.record(EditKind::Typing, now);
        let style = self.style_for(&target);
        self.doc.replace(target.clone(), text, &style);
        self.editing
            .replace_and_mark(Some(target), text, selected_utf16);
    }

    pub(super) fn unmark(&mut self) {
        self.editing.unmark();
    }

    pub(super) fn delete(&mut self, range: Range<usize>, now: Instant) {
        if range.is_empty() {
            return;
        }
        self.record(EditKind::Deleting, now);
        self.doc.replace(range.clone(), "", &RunStyle::default());
        self.editing.replace(Some(range), "");
    }

    /// Deletes the character before the caret, except that at the start of a heading, list
    /// item or quote it first turns the block back into a paragraph.
    pub(super) fn backspace(&mut self, now: Instant) {
        let selection = self.editing.selection();
        if selection.is_empty() {
            let (index, at) = self.doc.locate(selection.start);
            if at == 0 && self.doc.blocks[index].kind != BlockKind::Paragraph {
                self.record(EditKind::Step, now);
                self.doc.set_kind(index..=index, BlockKind::Paragraph);
                return;
            }
        }
        let start = if selection.is_empty() {
            self.editing.previous_grapheme(selection.start)
        } else {
            selection.start
        };
        self.delete(start..selection.end, now);
    }

    /// Enter: splits the block, or ends a list or quote when pressed on an empty line of it.
    pub(super) fn newline(&mut self, now: Instant) {
        let selection = self.editing.selection();
        let (index, at) = self.doc.locate(selection.start);
        let block = &self.doc.blocks[index];
        let ends_list = matches!(block.kind, BlockKind::ListItem { .. } | BlockKind::Quote);
        if selection.is_empty() && block.is_empty() && ends_list {
            self.record(EditKind::Step, now);
            self.doc.set_kind(index..=index, BlockKind::Paragraph);
            return;
        }
        if selection.is_empty() && at == 0 && !block.is_empty() {
            self.record(EditKind::Typing, now);
            self.doc.insert_block_before(index);
            self.editing.replace(Some(selection), "\n");
            return;
        }
        self.type_text(None, "\n", now);
    }

    /// Pastes plain text. A pasted web or mail address becomes a link, and with text
    /// selected it links that text instead of replacing it.
    pub(super) fn paste(&mut self, text: &str, now: Instant) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let url = text.trim();
        let selection = self.editing.selection();
        self.record(EditKind::Step, now);
        if is_link_target(url) {
            if selection.is_empty() {
                let style = RunStyle {
                    link: Some(url.to_owned()),
                    ..self.take_style(&selection)
                };
                self.doc.replace(selection.clone(), url, &style);
                self.editing.replace(Some(selection), url);
            } else {
                self.doc.set_link(&selection, Some(url));
            }
        } else {
            let style = self.take_style(&selection);
            self.doc.replace(selection.clone(), &text, &style);
            self.editing.replace(Some(selection), &text);
        }
        self.history.end_step();
    }

    /// Adds `mark` to the selection, or removes it if all of it has it. With nothing
    /// selected, it changes the marks for the next typed text instead.
    pub(super) fn toggle_mark(&mut self, mark: Marks, now: Instant) {
        let selection = self.editing.selection();
        if selection.is_empty() {
            let mut style = self.style_for(&selection);
            style.marks = if style.marks.contains(mark) {
                style.marks.without(mark)
            } else {
                style.marks.with(mark)
            };
            self.pending = Some(style);
            return;
        }
        self.record(EditKind::Step, now);
        self.doc.toggle_mark(&selection, mark);
    }

    /// Turns every block the selection touches into `kind`, or back into paragraphs if they
    /// all are that kind already. A list item keeps its depth when it changes list type.
    pub(super) fn toggle_kind(&mut self, kind: BlockKind, now: Instant) {
        let blocks = self.doc.blocks_in(&self.editing.selection());
        let all = blocks
            .clone()
            .all(|index| same_kind(self.doc.blocks[index].kind, kind));
        self.record(EditKind::Step, now);
        for block in &mut self.doc.blocks[blocks] {
            block.kind = match (all, kind, block.kind) {
                (true, _, _) => BlockKind::Paragraph,
                (_, BlockKind::ListItem { ordered, .. }, BlockKind::ListItem { depth, .. }) => {
                    BlockKind::ListItem { ordered, depth }
                }
                _ => kind,
            };
        }
    }

    /// Moves the list items in the selection `delta` levels deeper, from 0 to `MAX_LIST_DEPTH`.
    /// False when the selection has no list item, so Tab can do something else.
    pub(super) fn indent(&mut self, delta: i8, now: Instant) -> bool {
        let blocks = self.doc.blocks_in(&self.editing.selection());
        let in_list = blocks
            .clone()
            .any(|index| matches!(self.doc.blocks[index].kind, BlockKind::ListItem { .. }));
        if !in_list {
            return false;
        }
        self.record(EditKind::Step, now);
        for block in &mut self.doc.blocks[blocks] {
            if let BlockKind::ListItem { depth, .. } = &mut block.kind {
                *depth = depth.saturating_add_signed(delta).min(MAX_LIST_DEPTH);
            }
        }
        true
    }

    /// Cmd-K: removes the link at the caret or in the selection, or else links the
    /// selected text to `url`, or to the selected text itself when that is an address.
    pub(super) fn toggle_link(&mut self, url: Option<&str>, now: Instant) {
        let selection = self.editing.selection();
        if selection.is_empty() {
            if let Some((range, _)) = self.doc.link_at(selection.start) {
                self.record(EditKind::Step, now);
                self.doc.set_link(&range, None);
            }
            return;
        }
        if self.doc.has_link(&selection) {
            self.record(EditKind::Step, now);
            self.doc.set_link(&selection, None);
            return;
        }
        let selected = self.editing.selected_text().trim();
        let target = url
            .map(str::trim)
            .filter(|url| is_link_target(url))
            .or(is_link_target(selected).then_some(selected))
            .map(str::to_owned);
        if let Some(target) = target {
            self.record(EditKind::Step, now);
            self.doc.set_link(&selection, Some(&target));
        }
    }

    /// Whether the caret, or all of the selection, has this format.
    pub(super) fn has_format(&self, format: Format) -> bool {
        let selection = self.editing.selection();
        match format {
            Format::Mark(mark) if selection.is_empty() => {
                self.style_for(&selection).marks.contains(mark)
            }
            Format::Mark(mark) => self.doc.has_mark(&selection, mark),
            Format::Kind(kind) => self
                .doc
                .blocks_in(&selection)
                .all(|index| same_kind(self.doc.blocks[index].kind, kind)),
            Format::Link if selection.is_empty() => self.doc.link_at(selection.start).is_some(),
            Format::Link => self.doc.has_link(&selection),
        }
    }

    pub(super) fn clear_formatting(&mut self, now: Instant) {
        let selection = self.editing.selection();
        if selection.is_empty() {
            self.pending = Some(RunStyle::default());
            return;
        }
        self.record(EditKind::Step, now);
        self.doc.clear_formatting(&selection);
    }

    /// Swaps the signature in the document, or takes it out for `None`. The selection stays
    /// on the text it was on, and leaves a signature that goes away.
    pub(super) fn set_signature(&mut self, signature: Option<&RichDoc>, now: Instant) {
        let mut doc = self.doc.clone();
        doc.set_signature(signature);
        if doc == self.doc {
            return;
        }
        // A signature that was there before anything was typed is not a step to undo.
        if !self.history.is_empty() {
            self.record(EditKind::Step, now);
        }
        let moved = |offset| {
            let (index, at) = self.doc.locate(offset);
            let in_message = outside_signature(&self.doc.blocks[index]);
            let before = &self.doc.blocks[..index];
            let nth = before.iter().filter(|b| outside_signature(b)).count();
            let mut message = doc
                .blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| outside_signature(b));
            let found = if in_message {
                message.nth(nth).map(|(index, _)| (index, at))
            } else {
                let last = message.take(nth.max(1)).last();
                last.map(|(index, block)| (index, block.len()))
            };
            found.map_or(0, |(index, at)| doc.block_start(index) + at)
        };
        let selection = self.editing.selection();
        let selection = moved(selection.start)..moved(selection.end);
        let reversed = self.editing.is_reversed();
        self.editing.reset(doc.plain_text(), selection, reversed);
        self.doc = doc;
        self.pending = None;
    }

    pub(super) fn undo(&mut self) -> bool {
        let Some(snapshot) = self.history.undo(self.snapshot()) else {
            return false;
        };
        self.restore(snapshot);
        true
    }

    pub(super) fn redo(&mut self) -> bool {
        let Some(snapshot) = self.history.redo(self.snapshot()) else {
            return false;
        };
        self.restore(snapshot);
        true
    }

    /// Saves the state before an edit as an undo step, unless the edit continues a burst of
    /// typing or deleting.
    fn record(&mut self, kind: EditKind, now: Instant) {
        let (doc, editing) = (&self.doc, &self.editing);
        self.history
            .record(kind, now, || Snapshot::of(doc, editing));
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot::of(&self.doc, &self.editing)
    }

    fn restore(&mut self, snapshot: Snapshot) {
        let text = snapshot.doc.plain_text();
        self.doc = snapshot.doc;
        self.editing
            .reset(text, snapshot.selection, snapshot.reversed);
        self.pending = None;
    }

    fn style_for(&self, range: &Range<usize>) -> RunStyle {
        if let Some(pending) = &self.pending {
            return pending.clone();
        }
        let at = if range.is_empty() {
            range.start
        } else {
            self.editing.next_grapheme(range.start).min(range.end)
        };
        self.doc.typing_style(at)
    }

    fn take_style(&mut self, range: &Range<usize>) -> RunStyle {
        let style = self.style_for(range);
        self.pending = None;
        style
    }

    /// After a typed space, turns `# `, `- ` and the like at the start of a paragraph into
    /// that kind of block, as its own undo step so Cmd-Z brings the typed text back.
    fn apply_typed_shortcut(&mut self, now: Instant) {
        let (index, at) = self.doc.locate(self.editing.caret());
        let block = &self.doc.blocks[index];
        if block.kind != BlockKind::Paragraph || block.role == BlockRole::Signature {
            return;
        }
        let text = block.text();
        let Some(&(prefix, kind)) = TYPED_SHORTCUTS
            .iter()
            .find(|(prefix, _)| text.get(..at) == Some(*prefix))
        else {
            return;
        };
        self.record(EditKind::Step, now);
        let start = self.doc.block_start(index);
        let range = start..start + prefix.len();
        self.doc.replace(range.clone(), "", &RunStyle::default());
        self.doc.set_kind(index..=index, kind);
        self.editing.replace(Some(range), "");
    }
}

fn same_kind(a: BlockKind, b: BlockKind) -> bool {
    match (a, b) {
        (BlockKind::ListItem { ordered: x, .. }, BlockKind::ListItem { ordered: y, .. }) => x == y,
        _ => a == b,
    }
}

fn outside_signature(block: &Block) -> bool {
    block.role != BlockRole::Signature
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    struct Clock(Instant);

    impl Clock {
        fn tick(&mut self, millis: u64) -> Instant {
            self.0 += Duration::from_millis(millis);
            self.0
        }
    }

    fn typed(body: &mut Body, clock: &mut Clock, text: &str) {
        for c in text.chars() {
            body.type_text(None, c.encode_utf8(&mut [0; 4]), clock.tick(50));
        }
    }

    fn kinds(body: &Body) -> Vec<BlockKind> {
        body.doc.blocks.iter().map(|b| b.kind).collect()
    }

    fn agrees(body: &Body) {
        assert_eq!(body.doc.plain_text(), body.editing.text());
    }

    const BULLET: BlockKind = BlockKind::ListItem {
        ordered: false,
        depth: 0,
    };

    #[test]
    fn typing_a_prefix_makes_a_block_and_undo_keeps_the_typed_text() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "## ");
        assert_eq!(body.editing.text(), "");
        assert_eq!(kinds(&body), [BlockKind::Heading2]);
        body.undo();
        assert_eq!(body.editing.text(), "## ");
        assert_eq!(kinds(&body), [BlockKind::Paragraph]);
        agrees(&body);
    }

    #[test]
    fn swapping_the_signature_keeps_the_caret_in_the_message() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        let sam = RichDoc::from_plain_text("Sam\nExample Ltd");
        body.set_signature(Some(&sam), clock.tick(0));
        assert!(!body.undo(), "nothing was typed yet");
        typed(&mut body, &mut clock, "Hi");
        assert_eq!(body.editing.text(), "Hi\nSam\nExample Ltd");

        body.select_with(|e| e.move_to(1));
        let short = RichDoc::from_plain_text("S.");
        body.set_signature(Some(&short), clock.tick(50));
        assert_eq!(body.editing.text(), "Hi\nS.");
        assert_eq!(body.editing.selection(), 1..1);
        agrees(&body);

        // From inside the signature, the caret goes to the end of the message.
        body.select_with(|e| e.move_to(4));
        body.set_signature(None, clock.tick(50));
        assert_eq!(body.editing.text(), "Hi");
        assert_eq!(body.editing.selection(), 2..2);

        body.undo();
        body.undo();
        assert_eq!(body.editing.text(), "Hi\nSam\nExample Ltd");
        agrees(&body);
    }

    #[test]
    fn a_prefix_inside_a_paragraph_stays_text() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "a - b > c");
        assert_eq!(kinds(&body), [BlockKind::Paragraph]);
    }

    #[test]
    fn typing_undoes_in_bursts_split_by_a_pause_or_a_move() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "one");
        clock.tick(1500);
        typed(&mut body, &mut clock, " two");
        body.select_with(|e| e.move_to(0));
        typed(&mut body, &mut clock, ">");
        body.undo();
        assert_eq!(body.editing.text(), "one two");
        body.undo();
        assert_eq!(body.editing.text(), "one");
        body.redo();
        assert_eq!(body.editing.text(), "one two");
        body.undo();
        body.undo();
        assert_eq!(body.editing.text(), "");
        assert!(!body.undo());
    }

    #[test]
    fn enter_continues_a_list_and_ends_it_on_an_empty_item() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "- milk");
        body.newline(clock.tick(50));
        typed(&mut body, &mut clock, "eggs");
        body.newline(clock.tick(50));
        body.newline(clock.tick(50));
        typed(&mut body, &mut clock, "Thanks");
        assert_eq!(body.editing.text(), "milk\neggs\nThanks");
        assert_eq!(kinds(&body), [BULLET, BULLET, BlockKind::Paragraph]);
        agrees(&body);
    }

    #[test]
    fn enter_at_the_start_of_a_heading_pushes_it_down() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "# Title");
        body.select_with(|e| e.move_to(0));
        body.newline(clock.tick(50));
        assert_eq!(body.editing.text(), "\nTitle");
        assert_eq!(body.editing.caret(), 1);
        assert_eq!(kinds(&body), [BlockKind::Paragraph, BlockKind::Heading1]);
    }

    #[test]
    fn backspace_at_the_start_of_a_quote_unquotes_before_joining() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "Hi");
        body.newline(clock.tick(50));
        typed(&mut body, &mut clock, "> said");
        body.select_with(|e| e.move_to(3));
        body.backspace(clock.tick(50));
        assert_eq!(kinds(&body), [BlockKind::Paragraph, BlockKind::Paragraph]);
        body.backspace(clock.tick(50));
        assert_eq!(body.editing.text(), "Hisaid");
        agrees(&body);
    }

    #[test]
    fn a_mark_with_nothing_selected_styles_the_next_text() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "a");
        body.toggle_mark(Marks::BOLD, clock.tick(50));
        typed(&mut body, &mut clock, "bc");
        body.toggle_mark(Marks::BOLD, clock.tick(50));
        typed(&mut body, &mut clock, "d");
        assert!(body.doc.has_mark(&(1..3), Marks::BOLD));
        assert!(!body.doc.has_mark(&(3..4), Marks::BOLD));
        assert!(!body.doc.has_mark(&(0..1), Marks::BOLD));
    }

    #[test]
    fn a_mark_on_a_selection_toggles_and_undoes_alone() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "hello");
        body.select_with(|e| e.select(1..3, false));
        body.toggle_mark(Marks::ITALIC, clock.tick(50));
        body.toggle_mark(Marks::BOLD, clock.tick(50));
        let marks =
            |body: &Body| [Marks::ITALIC, Marks::BOLD].map(|mark| body.doc.has_mark(&(1..3), mark));
        assert_eq!(marks(&body), [true, true]);
        body.undo();
        assert_eq!(marks(&body), [true, false]);
        body.undo();
        assert_eq!(marks(&body), [false, false]);
        assert_eq!(body.editing.text(), "hello");
    }

    #[test]
    fn list_shortcuts_toggle_and_tab_changes_depth() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "one");
        assert!(!body.indent(1, clock.tick(50)));
        body.toggle_kind(BULLET, clock.tick(50));
        assert!(body.indent(1, clock.tick(50)));
        assert!(body.indent(5, clock.tick(50)));
        let numbered = BlockKind::ListItem {
            ordered: true,
            depth: 0,
        };
        body.toggle_kind(numbered, clock.tick(50));
        let deepest = BlockKind::ListItem {
            ordered: true,
            depth: MAX_LIST_DEPTH,
        };
        assert_eq!(kinds(&body), [deepest]);
        body.toggle_kind(numbered, clock.tick(50));
        assert_eq!(kinds(&body), [BlockKind::Paragraph]);
    }

    #[test]
    fn list_depth_stays_within_its_limits() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "- one");
        let mut depths = |delta, times| -> Vec<u8> {
            let depth = |body: &Body| match body.doc.blocks[0].kind {
                BlockKind::ListItem { depth, .. } => depth,
                kind => panic!("no longer a list: {kind:?}"),
            };
            let mut indent = || {
                body.indent(delta, clock.tick(50));
                depth(&body)
            };
            (0..times).map(|_| indent()).collect()
        };
        assert_eq!(depths(1, 4), [1, 2, 3, 3]);
        assert_eq!(depths(-1, 4), [2, 1, 0, 0]);
    }

    #[test]
    fn pasting_an_address_links_it_or_the_selection() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "see ");
        body.paste("https://example.com", clock.tick(50));
        typed(&mut body, &mut clock, " now");
        assert_eq!(
            body.doc.link_at(5),
            Some((4..23, "https://example.com".to_owned()))
        );
        body.select_with(|e| e.select(0..3, false));
        body.paste(" mailto:ana@example.com\n", clock.tick(50));
        assert_eq!(body.editing.text(), "see https://example.com now");
        assert!(body.doc.has_link(&(0..3)));
        let end = body.editing.text().len();
        body.select_with(|e| e.move_to(end));
        body.paste("two\r\nlines", clock.tick(50));
        assert_eq!(body.doc.blocks.len(), 2);
        agrees(&body);
    }

    #[test]
    fn cmd_k_links_an_address_and_removes_a_link() {
        let mut clock = Clock(Instant::now());
        let mut body = Body::default();
        typed(&mut body, &mut clock, "docs here");
        body.select_with(|e| e.select(0..4, false));
        body.toggle_link(Some("not a url"), clock.tick(50));
        assert!(!body.doc.has_link(&(0..4)));
        body.toggle_link(Some("https://example.com/docs"), clock.tick(50));
        assert!(body.doc.has_link(&(0..4)));
        body.select_with(|e| e.move_to(2));
        body.toggle_link(None, clock.tick(50));
        assert!(!body.doc.has_link(&(0..4)));
    }
}
