//! From a `Document` to GPUI elements.

use std::cell::Cell as StdCell;
use std::ops::Range;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Div, Font, FontStyle, FontWeight, Hsla, InteractiveElement, InteractiveText,
    IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement,
    StrikethroughStyle, Styled, StyledText, TextRun, TextSystem, UnderlineStyle, div, px, relative,
    white,
};

use super::{
    Align, Block, BoxStyle, Cell, Column, Container, Document, Inline, Length, LineHeight,
    MARKER_WIDTH, Table, Text, TextStyle, Valign,
};
use crate::theme::{BODY_FONT, Theme};

const MONO_FONT: &str = "Menlo";

/// Draws the document as wide as what it is in. `id` tells it from others in the window.
pub(crate) fn render(document: &Document, id: &str, cx: &App) -> Div {
    draw(document, id, false, cx)
}

/// Like `render`, for release notes: quieter text, and bullets at the left edge.
pub(crate) fn render_notes(document: &Document, id: &str, cx: &App) -> Div {
    draw(document, id, true, cx)
}

fn draw(document: &Document, id: &str, notes: bool, cx: &App) -> Div {
    let theme = *Theme::get(cx);
    let on_paper = document.coloured && theme.is_dark;
    let paper = document.background.or(on_paper.then(white));
    let colors = if on_paper { Theme::light() } else { theme };
    let text = if notes {
        colors.text_muted
    } else {
        colors.text
    };
    let painter = Painter {
        id,
        count: StdCell::new(0),
        notes,
        text,
        border: colors.border,
        link: colors.link,
    };
    column()
        .w_full()
        .overflow_hidden()
        .text_color(text)
        .when_some(paper, |this, color| this.p_4().rounded(px(8.)).bg(color))
        .children(painter.blocks(&document.blocks))
}

fn font(style: &TextStyle) -> Font {
    let family = if style.mono { MONO_FONT } else { BODY_FONT };
    Font {
        weight: FontWeight(style.weight),
        style: if style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..gpui::font(family)
    }
}

/// What `parse` measures text with.
pub(crate) fn measure(fonts: Arc<TextSystem>) -> impl Fn(&str, &TextStyle) -> f32 {
    move |text, style| {
        let font = fonts.resolve_font(&font(style));
        let width = |c| fonts.layout_width(font, px(style.size), c);
        text.chars().map(width).sum::<Pixels>().into()
    }
}

fn column() -> Div {
    // Without a minimum width of 0, a long line would not wrap but push the box wider.
    div().flex().flex_col().min_w_0()
}

struct Painter<'a> {
    id: &'a str,
    /// Numbers the parts that take clicks, as GPUI tells them apart by id.
    count: StdCell<usize>,
    notes: bool,
    text: Hsla,
    border: Hsla,
    link: Hsla,
}

impl Painter<'_> {
    fn next_id(&self) -> SharedString {
        let count = self.count.get();
        self.count.set(count + 1);
        format!("{}-{count}", self.id).into()
    }

    fn blocks(&self, blocks: &[Block]) -> Vec<AnyElement> {
        blocks
            .iter()
            .map(|block| match block {
                Block::Text(text) => self.text(text).w_full().into_any_element(),
                Block::Flow(align, line) => self.flow(*align, line).into_any_element(),
                Block::Container(container) => self.container(container, false),
                Block::Table(table) => self.table(table).into_any_element(),
                Block::Rule(style) => self.rule(style).into_any_element(),
            })
            .collect()
    }

    fn flow(&self, align: Align, line: &[Inline]) -> Div {
        div()
            .flex()
            .flex_wrap()
            .w_full()
            .items_center()
            .map(|this| match align {
                Align::Left => this.justify_start(),
                Align::Center => this.justify_center(),
                Align::Right => this.justify_end(),
            })
            .children(line.iter().map(|item| match item {
                Inline::Text(text) => self.text(text).min_w_0().max_w_full().into_any_element(),
                Inline::Box(container) => self.container(container, true),
            }))
    }

    fn text(&self, text: &Text) -> Div {
        let line_height = match text.line_height {
            LineHeight::Times(times) => text.size * times,
            LineHeight::Px(px) => px.max(text.size),
        };
        div()
            .text_size(px(text.size))
            .line_height(px(line_height))
            .map(|this| match text.align {
                Align::Left => this.text_left(),
                Align::Center => this.text_center(),
                Align::Right => this.text_right(),
            })
            .child(self.runs(text))
    }

    fn runs(&self, text: &Text) -> AnyElement {
        let mut links: Vec<(Range<usize>, SharedString)> = vec![];
        let mut start = 0;
        let runs = text
            .spans
            .iter()
            .flat_map(|(len, style)| {
                let (from, end) = (start, start + len);
                if let Some(link) = &style.link {
                    match links.last_mut() {
                        Some((range, last)) if range.end == start && last == link => {
                            range.end = end;
                        }
                        _ => links.push((start..end, link.clone())),
                    }
                }
                start = end;
                let run = self.run(*len, style);
                if text.align == Align::Left {
                    vec![run]
                } else {
                    line_by_word(run, &text.text[from..end])
                }
            })
            .collect();
        let styled = StyledText::new(text.text.clone()).with_runs(runs);
        if links.is_empty() {
            return styled.into_any_element();
        }
        let id = self.next_id();
        let selector = id.to_string();
        let (ranges, links): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        let text = InteractiveText::new(id, styled)
            .on_click(ranges, move |i, _, cx| cx.open_url(&links[i]));
        div()
            .debug_selector(|| selector)
            .child(text)
            .into_any_element()
    }

    fn run(&self, len: usize, style: &TextStyle) -> TextRun {
        let default = if style.anchor { self.link } else { self.text };
        TextRun {
            len,
            font: font(style),
            color: style.color.unwrap_or(default),
            background_color: style.background,
            underline: style.underline.then(|| UnderlineStyle {
                thickness: px(1.),
                ..UnderlineStyle::default()
            }),
            strikethrough: style.strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                ..StrikethroughStyle::default()
            }),
        }
    }

    fn container(&self, container: &Container, inline: bool) -> AnyElement {
        let children = self.blocks(&container.children);
        let content = match &container.marker {
            None => column().children(children),
            Some(marker) => div()
                .flex()
                .items_start()
                .child(self.text(marker).flex_none().pr_2().map(|this| {
                    if self.notes {
                        // At least, as a number needs more room than a bullet.
                        this.min_w(px(16.))
                    } else {
                        this.w(px(MARKER_WIDTH))
                    }
                }))
                .child(column().flex_1().children(children)),
        };
        let content = self.boxed(content, &container.style, inline).when(
            inline && container.valign == Valign::Top,
            Styled::self_start,
        );
        let Some(link) = container.link.clone() else {
            return content.into_any_element();
        };
        let id = self.next_id();
        let selector = id.to_string();
        content
            .id(id)
            .debug_selector(|| selector)
            .cursor_pointer()
            .on_click(move |_, _, cx| cx.open_url(&link))
            .into_any_element()
    }

    fn rule(&self, style: &BoxStyle) -> Div {
        let drawn = style.border.top > 0. || style.background.is_some() || style.min_height > 0.;
        self.boxed(div(), style, false)
            .when(!drawn, |this| this.h(px(1.)).bg(self.border))
            .flex_none()
    }

    /// Margins, size and colours. A block fills the width unless told otherwise; an inline
    /// box is as wide as what is in it.
    fn boxed(&self, content: Div, style: &BoxStyle, inline: bool) -> Div {
        let full = style.width == Some(Length::Part(1.));
        let width = style.width.filter(|_| inline || !full);
        let narrower = width.is_some() || style.max_width.is_some();
        let max_width = style.max_width.unwrap_or(f32::INFINITY);
        self.decorated(content, style)
            .mt(px(style.margin.top))
            .mr(px(style.margin.right))
            .mb(px(style.margin.bottom))
            .ml(px(style.margin.left))
            .map(|this| match width {
                Some(Length::Px(width)) => this.w(px(width.min(max_width))).max_w_full(),
                Some(Length::Part(part)) => this.w(relative(part)),
                None if style.max_width.is_some() && !inline => this.w_full(),
                None => this.when(inline, |this| this.max_w_full()),
            })
            .when(max_width.is_finite() && !is_px(width), |this| {
                this.max_w(px(max_width))
            })
            .when(narrower && !inline, |this| match style.position {
                Align::Left => this,
                Align::Center => this.mx_auto(),
                Align::Right => this.ml_auto(),
            })
    }

    fn decorated(&self, content: Div, style: &BoxStyle) -> Div {
        content
            .pt(px(style.padding.top))
            .pr(px(style.padding.right))
            .pb(px(style.padding.bottom))
            .pl(px(style.padding.left))
            .border_t(px(style.border.top))
            .border_r(px(style.border.right))
            .border_b(px(style.border.bottom))
            .border_l(px(style.border.left))
            .border_color(style.border_color.unwrap_or(self.border))
            .rounded(px(style.radius))
            .when(style.min_height > 0., |this| {
                this.min_h(px(style.min_height))
            })
            .when_some(style.background, |this, color| this.bg(color))
    }

    fn table(&self, table: &Table) -> Div {
        let gap = px(table.spacing);
        let rows = table.rows.iter().map(|row| {
            let mut at = 0;
            let cells = row.cells.iter().map(|cell| {
                let covered = &table.columns[at..at + cell.span];
                at += cell.span;
                self.cell(cell, covered, &table.columns)
            });
            div()
                .flex()
                .w_full()
                .gap(gap)
                .when_some(row.background, |this, color| this.bg(color))
                .children(cells)
        });
        let mut style = table.style.clone();
        if style.width.is_none() {
            // Only as wide as it needs to be, as in a browser.
            let columns: f32 = table.columns.iter().map(Column::wanted).sum();
            let gaps = table.spacing * (table.columns.len() + 1) as f32;
            let around = style.padding.horizontal() + style.border.horizontal();
            style.width = Some(Length::Px(columns + gaps + around));
        }
        let content = column().gap(gap).children(rows);
        self.boxed(column().child(content.p(gap)), &style, false)
    }

    fn cell(&self, cell: &Cell, covered: &[Column], all: &[Column]) -> Div {
        let parts: Option<f32> = covered
            .iter()
            .map(|column| match column.width {
                Some(Length::Part(part)) => Some(part),
                _ => None,
            })
            .sum();
        // Room left over goes to the columns that did not ask for a width.
        let some_open = all.iter().any(|column| column.width.is_none());
        let grow: f32 = covered
            .iter()
            .filter(|column| !some_open || column.width.is_none())
            .map(|column| column.wanted().max(1.))
            .sum();
        self.decorated(column(), &cell.style)
            .map(|this| match parts {
                Some(parts) => this.flex_basis(relative(parts)),
                None => this.flex_basis(px(covered.iter().map(Column::wanted).sum())),
            })
            .flex_grow(grow)
            .flex_shrink_1()
            .min_w(px(covered.iter().map(|column| column.min).sum()))
            .map(|this| match cell.valign {
                Valign::Top => this.justify_start(),
                Valign::Middle => this.justify_center(),
                Valign::Bottom => this.justify_end(),
            })
            .children(self.blocks(&cell.children))
    }
}

/// Takes the lines under and through a text off its spaces. Where a line wraps, GPUI would
/// start the next one's at the left edge, which is only right for text that starts there too.
fn line_by_word(run: TextRun, text: &str) -> Vec<TextRun> {
    if run.underline.is_none() && run.strikethrough.is_none() {
        return vec![run];
    }
    let bare = TextRun {
        underline: None,
        strikethrough: None,
        ..run.clone()
    };
    text.split_inclusive([' ', '\n'])
        .flat_map(|piece| {
            let word = piece.trim_end_matches([' ', '\n']).len();
            [(word, &run), (piece.len() - word, &bare)]
        })
        .filter(|(len, _)| *len > 0)
        .map(|(len, run)| TextRun { len, ..run.clone() })
        .collect()
}

fn is_px(width: Option<Length>) -> bool {
    matches!(width, Some(Length::Px(_)))
}
