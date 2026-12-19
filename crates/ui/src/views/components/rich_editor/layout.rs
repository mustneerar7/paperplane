//! Lays the document out for a given width: one wrapped line per block, stacked top to
//! bottom, with list markers in a gutter and quotes indented. It also answers the questions
//! that need the layout: where an offset is drawn, which offset is under a point, and which
//! rectangles a selection covers.
//!
//! Positions here are relative to the top-left of the content, before scrolling.

use std::ops::Range;

use gpui::{
    Bounds, Font, FontStyle, FontWeight, Hsla, Pixels, Point, ShapedLine, SharedString,
    StrikethroughStyle, TextRun, UnderlineStyle, Window, WrappedLine, point, px, size,
};
use paperplane_core::{Block, BlockKind, BlockRole, ListCounter, MAX_LIST_DEPTH, Marks, RichDoc};

use crate::html::MARKER_WIDTH;
use crate::theme::{BODY_FONT, Theme};

pub(super) const PADDING_TOP: Pixels = px(8.);
pub(super) const PADDING_BOTTOM: Pixels = px(24.);
const QUOTE_INDENT: Pixels = px(14.);
const QUOTE_BAR: Pixels = px(2.);
const MARKER_GAP: Pixels = px(6.);
/// The space above the signature, the same as in the mail we send.
const SIGNATURE_GAP: Pixels = px(12.);
const BODY_SIZE: Pixels = px(14.);
const BODY_LINE: Pixels = px(20.);

pub(super) struct Layout {
    pub(super) blocks: Vec<BlockLayout>,
    pub(super) width: Pixels,
    pub(super) height: Pixels,
}

pub(super) struct BlockLayout {
    /// The block's first offset in the document's plain text.
    pub(super) start: usize,
    pub(super) len: usize,
    pub(super) top: Pixels,
    /// Where the text starts, after any marker gutter or quote indent.
    pub(super) left: Pixels,
    pub(super) line_height: Pixels,
    /// None for an empty block, which still takes one line.
    pub(super) line: Option<WrappedLine>,
    pub(super) marker: Option<(ShapedLine, Point<Pixels>)>,
    pub(super) quote: bool,
}

impl BlockLayout {
    pub(super) fn height(&self) -> Pixels {
        self.line
            .as_ref()
            .map_or(self.line_height, |line| line.size(self.line_height).height)
    }

    fn bottom(&self) -> Pixels {
        self.top + self.height()
    }

    fn position(&self, local: usize) -> Point<Pixels> {
        let at = self
            .line
            .as_ref()
            .and_then(|line| line.position_for_index(local.min(self.len), self.line_height))
            .unwrap_or_default();
        point(self.left + at.x, self.top + at.y)
    }
}

/// Colours the layout draws text in.
pub(super) struct Colors {
    pub(super) text: Hsla,
    pub(super) muted: Hsla,
    pub(super) link: Hsla,
}

impl Colors {
    pub(super) fn new(theme: &Theme) -> Self {
        Self {
            text: theme.text,
            muted: theme.text_muted,
            link: theme.link,
        }
    }
}

impl Layout {
    /// Lays out `doc` at `width`, underlining `marked`, the text an input method is composing.
    pub(super) fn new(
        doc: &RichDoc,
        marked: Option<Range<usize>>,
        width: Pixels,
        colors: &Colors,
        window: &mut Window,
    ) -> Self {
        let mut blocks = Vec::with_capacity(doc.blocks.len());
        let mut counter = ListCounter::default();
        let mut top = PADDING_TOP;
        let mut start = 0;
        let mut in_signature = true;
        for block in &doc.blocks {
            let is_signature = block.role == BlockRole::Signature;
            if is_signature && !in_signature {
                top += SIGNATURE_GAP;
            }
            in_signature = is_signature;
            let look = Look::of(block.kind, colors);
            let marker = marker(block.kind, &mut counter).map(|text| {
                let line = shape_marker(text, colors.muted, window);
                let x = look.left - MARKER_GAP - line.width;
                (line, point(x, top))
            });
            let len = block.len();
            let marked = marked
                .clone()
                .map(|r| r.start.saturating_sub(start)..r.end.saturating_sub(start).min(len))
                .filter(|r| r.start < r.end);
            let line = (len > 0).then(|| {
                let runs = runs(block, &look, colors, marked);
                let wrap = (width - look.left).max(px(1.));
                window
                    .text_system()
                    .shape_text(block.text().into(), look.size, &runs, Some(wrap), None)
                    .ok()
                    .and_then(|lines| lines.into_iter().next())
            });
            let layout = BlockLayout {
                start,
                len,
                top,
                left: look.left,
                line_height: look.line_height,
                line: line.flatten(),
                marker,
                quote: block.kind == BlockKind::Quote,
            };
            top += layout.height();
            start += len + 1;
            blocks.push(layout);
        }
        Self {
            blocks,
            width,
            height: top + PADDING_BOTTOM,
        }
    }

    /// The top-left of a caret at `offset`, and its height.
    pub(super) fn caret(&self, offset: usize) -> (Point<Pixels>, Pixels) {
        let Some(block) = self.block_at(offset) else {
            return (point(px(0.), PADDING_TOP), BODY_LINE);
        };
        (block.position(offset - block.start), block.line_height)
    }

    /// The offset nearest to `position`.
    pub(super) fn offset_at(&self, position: Point<Pixels>) -> usize {
        let Some(block) = self
            .blocks
            .iter()
            .find(|block| position.y < block.bottom())
            .or(self.blocks.last())
        else {
            return 0;
        };
        let Some(line) = &block.line else {
            return block.start;
        };
        let local = point(
            (position.x - block.left).max(px(0.)),
            (position.y - block.top).clamp(px(0.), block.height() - px(1.)),
        );
        let index = match line.closest_index_for_position(local, block.line_height) {
            Ok(index) | Err(index) => index,
        };
        block.start + index.min(block.len)
    }

    /// The offset one line above or below `offset`, nearest to `x`, or None past the first or
    /// last line.
    pub(super) fn offset_beside(&self, offset: usize, x: Pixels, down: bool) -> Option<usize> {
        let (at, height) = self.caret(offset);
        let index = self.blocks.iter().rposition(|b| b.start <= offset)?;
        let block = &self.blocks[index];
        // Into the next block by its own edge, since there can be space between two.
        let y = if down {
            let below = at.y + height;
            if below < block.bottom() {
                below
            } else {
                self.blocks.get(index + 1)?.top
            }
        } else if at.y > block.top {
            at.y - px(1.)
        } else {
            self.blocks[index.checked_sub(1)?].bottom() - px(1.)
        };
        Some(self.offset_at(point(x, y)))
    }

    /// Whether `position` is in the empty space under the last line.
    pub(super) fn is_below_text(&self, position: Point<Pixels>) -> bool {
        self.blocks
            .last()
            .is_some_and(|last| position.y >= last.bottom())
    }

    /// The start and end of the wrapped line holding `offset`.
    pub(super) fn line_bounds(&self, offset: usize) -> Range<usize> {
        let (at, _) = self.caret(offset);
        self.offset_at(point(px(-1.), at.y))..self.offset_at(point(Pixels::MAX, at.y))
    }

    /// The rectangles a selection of `range` covers. A selection that goes on past the end of
    /// a line reaches the right edge.
    pub(super) fn selection(&self, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut rects = Vec::new();
        for block in &self.blocks {
            let end = block.start + block.len;
            if range.end < block.start || range.start > end || range.is_empty() {
                continue;
            }
            let from = range.start.max(block.start) - block.start;
            let to = range.end.min(end) - block.start;
            let past_end = range.end > end;
            if from == to && !past_end {
                continue;
            }
            let a = block.position(from);
            let b = block.position(to);
            let height = block.line_height;
            let right = |x: Pixels| if past_end { self.width } else { x };
            let mut row = |left: Pixels, right: Pixels, top: Pixels| {
                if right > left {
                    rects.push(Bounds::new(point(left, top), size(right - left, height)));
                }
            };
            if a.y == b.y {
                row(a.x, right(b.x), a.y);
                continue;
            }
            row(a.x, self.width, a.y);
            let mut y = a.y + height;
            while y < b.y {
                row(block.left, self.width, y);
                y += height;
            }
            row(block.left, right(b.x), b.y);
        }
        rects
    }

    fn block_at(&self, offset: usize) -> Option<&BlockLayout> {
        self.blocks
            .iter()
            .rev()
            .find(|block| block.start <= offset)
            .or(self.blocks.first())
    }
}

/// How a kind of block is drawn.
struct Look {
    size: Pixels,
    line_height: Pixels,
    weight: FontWeight,
    color: Hsla,
    left: Pixels,
}

impl Look {
    fn of(kind: BlockKind, colors: &Colors) -> Self {
        let body = Self {
            size: BODY_SIZE,
            line_height: BODY_LINE,
            weight: FontWeight::NORMAL,
            color: colors.text,
            left: px(0.),
        };
        match kind {
            BlockKind::Paragraph => body,
            BlockKind::Heading1 => Self {
                size: px(20.),
                line_height: px(30.),
                weight: FontWeight::SEMIBOLD,
                ..body
            },
            BlockKind::Heading2 => Self {
                size: px(16.),
                line_height: px(24.),
                weight: FontWeight::SEMIBOLD,
                ..body
            },
            BlockKind::ListItem { depth, .. } => Self {
                left: px(MARKER_WIDTH) * (f32::from(depth.min(MAX_LIST_DEPTH)) + 1.),
                ..body
            },
            BlockKind::Quote => Self {
                left: QUOTE_INDENT,
                color: colors.muted,
                ..body
            },
        }
    }
}

/// The bullet or number of a list item.
fn marker(kind: BlockKind, counter: &mut ListCounter) -> Option<SharedString> {
    let number = counter.next(kind);
    let BlockKind::ListItem { ordered, depth } = kind else {
        return None;
    };
    if ordered {
        return Some(format!("{number}.").into());
    }
    Some(["•", "◦", "▪", "▪"][usize::from(depth.min(MAX_LIST_DEPTH))].into())
}

fn shape_marker(text: SharedString, color: Hsla, window: &mut Window) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: gpui::font(BODY_FONT),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text, BODY_SIZE, &[run], None)
}

fn runs(block: &Block, look: &Look, colors: &Colors, marked: Option<Range<usize>>) -> Vec<TextRun> {
    let mut runs = Vec::with_capacity(block.runs.len() + 2);
    for run in &block.runs {
        let color = if run.link.is_some() {
            colors.link
        } else {
            look.color
        };
        let underlined = run.marks.contains(Marks::UNDERLINE) || run.link.is_some();
        runs.push(TextRun {
            len: run.text.len(),
            font: Font {
                weight: if run.marks.contains(Marks::BOLD) {
                    FontWeight::BOLD
                } else {
                    look.weight
                },
                style: if run.marks.contains(Marks::ITALIC) {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..gpui::font(BODY_FONT)
            },
            color,
            background_color: None,
            underline: underlined.then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: run
                .marks
                .contains(Marks::STRIKE)
                .then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(color),
                }),
        });
    }
    match marked {
        Some(marked) => underline(runs, marked),
        None => runs,
    }
}

/// Splits `runs` so the `marked` bytes can be underlined on their own.
fn underline(runs: Vec<TextRun>, marked: Range<usize>) -> Vec<TextRun> {
    let mut out = Vec::with_capacity(runs.len() + 2);
    let mut start = 0;
    for run in runs {
        let end = start + run.len;
        let cuts = [
            start,
            marked.start.clamp(start, end),
            marked.end.clamp(start, end),
            end,
        ];
        for piece in cuts.windows(2) {
            if piece[0] < piece[1] {
                let inside = piece[0] >= marked.start && piece[1] <= marked.end;
                out.push(TextRun {
                    len: piece[1] - piece[0],
                    underline: if inside {
                        Some(UnderlineStyle {
                            thickness: px(1.),
                            color: Some(run.color),
                            wavy: false,
                        })
                    } else {
                        run.underline
                    },
                    ..run.clone()
                });
            }
        }
        start = end;
    }
    out
}

/// The quote bar beside a block, relative to the content.
pub(super) fn quote_bar(block: &BlockLayout) -> Bounds<Pixels> {
    Bounds::new(point(px(0.), block.top), size(QUOTE_BAR, block.height()))
}
