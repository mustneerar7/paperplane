//! The text field's state, kept apart from GPUI so it can be tested on its own. The rich body
//! editor reuses it for the plain text of its document.
//!
//! It knows the text, the selection, the text an input method is still composing, and where
//! the caret should land: by character, by word as Option-Arrow moves on macOS, or by
//! UTF-16 position as macOS input methods count. It draws nothing and sends no events.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Editing {
    text: String,
    selection: Range<usize>,
    /// The caret is at the start of `selection` rather than its end.
    reversed: bool,
    /// Text an input method is still composing, such as kana before it becomes kanji.
    marked: Option<Range<usize>>,
}

impl Editing {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    pub(crate) fn is_reversed(&self) -> bool {
        self.reversed
    }

    pub(crate) fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub(crate) fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    pub(crate) fn selected_text(&self) -> &str {
        &self.text[self.selection.clone()]
    }

    #[cfg(test)]
    pub(crate) fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.move_to(self.text.len());
        self.marked = None;
    }

    /// Swaps in other text and selection at once, as undo does.
    pub(crate) fn reset(&mut self, text: String, selection: Range<usize>, reversed: bool) {
        self.text = text;
        self.marked = None;
        self.select(selection, reversed);
    }

    pub(crate) fn move_to(&mut self, offset: usize) {
        let offset = self.clamp(offset);
        self.selection = offset..offset;
        self.reversed = false;
    }

    pub(crate) fn select_to(&mut self, offset: usize) {
        let offset = self.clamp(offset);
        if self.reversed {
            self.selection.start = offset;
        } else {
            self.selection.end = offset;
        }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
    }

    pub(crate) fn select(&mut self, range: Range<usize>, reversed: bool) {
        self.selection = self.clamp(range.start)..self.clamp(range.end);
        self.reversed = reversed;
    }

    pub(crate) fn select_all(&mut self) {
        self.select(0..self.text.len(), false);
    }

    pub(crate) fn select_word_at(&mut self, offset: usize) {
        let offset = self.clamp(offset);
        let found = self
            .text
            .split_word_bound_indices()
            .map(|(start, word)| start..start + word.len())
            .find(|word| word.contains(&offset) || word.end == offset && offset == self.text.len());
        match found {
            Some(word) => self.select(word, false),
            None => self.move_to(offset),
        }
    }

    /// Puts `new_text` over `range`, or else over the marked text, or else over the selection,
    /// and leaves the caret after it.
    pub(crate) fn replace(&mut self, range: Option<Range<usize>>, new_text: &str) {
        let range = self.target(range);
        self.text.replace_range(range.clone(), new_text);
        self.move_to(range.start + new_text.len());
        self.marked = None;
    }

    /// Like `replace`, but keeps `new_text` marked as still being composed. `selected` is
    /// relative to `new_text`, in UTF-16 units, as input methods send it.
    pub(crate) fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = self.target(range);
        self.text.replace_range(range.clone(), new_text);
        let inserted = range.start..range.start + new_text.len();
        self.marked = (!new_text.is_empty()).then(|| inserted.clone());
        match selected {
            Some(selected) => {
                let start_utf16 = self.to_utf16(range.start);
                let len_utf16 = new_text.encode_utf16().count();
                let start = self.offset_from_utf16(start_utf16 + selected.start.min(len_utf16));
                let end = self.offset_from_utf16(start_utf16 + selected.end.min(len_utf16));
                self.select(start..end, false);
            }
            None => self.move_to(inserted.end),
        }
    }

    pub(crate) fn unmark(&mut self) {
        self.marked = None;
    }

    pub(crate) fn previous_grapheme(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .map(|(start, _)| start)
            .find(|&start| start < offset)
            .unwrap_or(0)
    }

    pub(crate) fn next_grapheme(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(start, _)| start)
            .find(|&start| start > offset)
            .unwrap_or(self.text.len())
    }

    /// The start of the word before `offset`, skipping spaces and punctuation, as Option-Left
    /// does on macOS.
    pub(crate) fn previous_word(&self, offset: usize) -> usize {
        let mut start = 0;
        let mut in_word = false;
        for (index, c) in self.text[..self.clamp(offset)].char_indices().rev() {
            if is_word_char(c) {
                in_word = true;
            } else if in_word {
                start = index + c.len_utf8();
                break;
            }
        }
        start
    }

    /// The end of the word after `offset`, skipping spaces and punctuation, as Option-Right
    /// does on macOS.
    pub(crate) fn next_word(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        let mut in_word = false;
        for (index, c) in self.text[offset..].char_indices() {
            if is_word_char(c) {
                in_word = true;
            } else if in_word {
                return offset + index;
            }
        }
        self.text.len()
    }

    pub(crate) fn to_utf16(&self, offset: usize) -> usize {
        self.text[..self.clamp(offset)].encode_utf16().count()
    }

    pub(crate) fn offset_from_utf16(&self, offset_utf16: usize) -> usize {
        let mut utf16 = 0;
        for (index, c) in self.text.char_indices() {
            if utf16 >= offset_utf16 {
                return index;
            }
            utf16 += c.len_utf16();
        }
        self.text.len()
    }

    pub(crate) fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }

    pub(crate) fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    /// The range `replace` would put text over.
    pub(crate) fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.clone())
    }

    /// Past the end, or inside a character, moves back to the nearest character boundary.
    fn clamp(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editing(text: &str) -> Editing {
        let mut editing = Editing::default();
        editing.set_text(text);
        editing
    }

    #[test]
    fn set_text_puts_the_caret_at_the_end() {
        let editing = editing("hello");
        assert_eq!(editing.selection(), 5..5);
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut editing = editing("hello world");
        editing.select(6..11, false);
        editing.replace(None, "there");
        assert_eq!(editing.text(), "hello there");
        assert_eq!(editing.selection(), 11..11);
    }

    #[test]
    fn selecting_past_the_anchor_flips_the_direction() {
        let mut editing = editing("abcdef");
        editing.move_to(3);
        editing.select_to(5);
        assert_eq!((editing.selection(), editing.is_reversed()), (3..5, false));
        editing.select_to(1);
        assert_eq!((editing.selection(), editing.is_reversed()), (1..3, true));
        assert_eq!(editing.caret(), 1);
    }

    #[test]
    fn grapheme_moves_step_over_a_whole_emoji() {
        let family = "👨‍👩‍👧";
        let editing = editing(&format!("a{family}b"));
        let after = 1 + family.len();
        assert_eq!(editing.next_grapheme(1), after);
        assert_eq!(editing.previous_grapheme(after), 1);
        assert_eq!(editing.previous_grapheme(0), 0);
        assert_eq!(
            editing.next_grapheme(editing.text().len()),
            editing.text().len()
        );
    }

    #[test]
    fn word_moves_skip_spaces_and_punctuation() {
        let editing = editing("ana@studio.test, bo");
        let len = editing.text().len();
        assert_eq!(editing.previous_word(len), 17);
        assert_eq!(editing.previous_word(17), 11);
        assert_eq!(editing.previous_word(11), 4);
        assert_eq!(editing.previous_word(4), 0);
        assert_eq!(editing.next_word(0), 3);
        assert_eq!(editing.next_word(3), 10);
        assert_eq!(editing.next_word(15), len);
    }

    #[test]
    fn double_click_selects_the_word_under_it() {
        let mut editing = editing("hello brave world");
        editing.select_word_at(8);
        assert_eq!(editing.selected_text(), "brave");
        editing.select_word_at(editing.text().len());
        assert_eq!(editing.selected_text(), "world");
    }

    #[test]
    fn utf16_offsets_round_trip_through_non_ascii_text() {
        let editing = editing("e🙂漢");
        assert_eq!(editing.to_utf16(editing.text().len()), 4);
        assert_eq!(editing.range_from_utf16(&(1..3)), 1..5);
        assert_eq!(editing.range_to_utf16(&(1..5)), 1..3);
        assert_eq!(editing.offset_from_utf16(99), editing.text().len());
    }

    #[test]
    fn offsets_inside_a_character_snap_back_to_its_start() {
        let mut editing = editing("漢字");
        editing.move_to(1);
        assert_eq!(editing.selection(), 0..0);
        editing.move_to(99);
        assert_eq!(editing.selection(), 6..6);
    }

    #[test]
    fn composing_text_stays_marked_until_committed() {
        let mut editing = editing("A🙂Z");
        editing.select(1..5, false);
        editing.replace_and_mark(None, "é🙂", Some(1..3));
        assert_eq!(editing.text(), "Aé🙂Z");
        assert_eq!(editing.marked(), Some(1..7));
        assert_eq!(editing.selection(), 3..7);

        editing.replace_and_mark(None, "漢", Some(1..1));
        assert_eq!(editing.text(), "A漢Z");
        assert_eq!(editing.marked(), Some(1..4));
        assert_eq!(editing.selection(), 4..4);

        editing.replace(None, "字");
        assert_eq!(editing.text(), "A字Z");
        assert_eq!(editing.marked(), None);
        assert_eq!(editing.selection(), 4..4);
    }
}
