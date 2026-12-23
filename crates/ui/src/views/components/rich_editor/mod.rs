//! The message body editor: formatted, multi-line text with headings, lists, quotes, inline
//! styles and links.
//!
//! The work is split in four:
//! - `body.rs` holds the document, the selection and undo, and applies the editing rules,
//!   with no GPUI in it. The rules on the document itself live in core's `rich_edit.rs`.
//! - `layout.rs` wraps the document to a width and maps between offsets and positions.
//! - This file is the GPUI view: it turns keys, mouse and input-method calls into calls on
//!   `Body`, and keeps the caret blinking.
//! - `element.rs` draws the editor and scrolls it.
//!
//! `format_bar.rs` is the row of buttons that goes with it, for windows that want one.
//!
//! Key bindings live in `RichEditor::init` and only apply inside the "RichEditor" key
//! context. Positions are byte offsets into the document's plain text, the blocks joined by
//! `\n`, except in the `EntityInputHandler` methods, where macOS speaks UTF-16.

mod body;
mod element;
mod format_bar;
mod layout;

use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollEvent, Styled,
    Subscription, Task, UTF16Selection, Window, actions, div, point, px, size,
};
use paperplane_core::{BlockKind, Marks, RichDoc};

use crate::actions::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use crate::keys::{self, mac, other, shared};
use body::Body;
use element::EditorElement;
pub(crate) use format_bar::format_bar;
use layout::Layout;

const CONTEXT: &str = "RichEditor";
const BLINK_INTERVAL: Duration = Duration::from_millis(500);
const SCROLL_LINE: Pixels = px(20.);

actions!(
    rich_editor,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToLineStart,
        DeleteToLineEnd,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        LineStart,
        LineEnd,
        DocStart,
        DocEnd,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectToLineStart,
        SelectToLineEnd,
        SelectToDocStart,
        SelectToDocEnd,
        Newline,
        Indent,
        Outdent,
        Bold,
        Italic,
        Underline,
        Strikethrough,
        Heading1,
        Heading2,
        BodyText,
        BulletList,
        NumberedList,
        Quote,
        Link,
        ClearFormatting,
        ShowCharacterPalette,
    ]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RichEditorEvent {
    /// The text or its formatting changed, other than through `set_doc`.
    Changed,
}

impl EventEmitter<RichEditorEvent> for RichEditor {}

/// Something a piece of text has or has not, and that a button can turn on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Mark(Marks),
    Kind(BlockKind),
    Link,
}

pub(crate) struct RichEditor {
    focus_handle: FocusHandle,
    body: Body,
    scroll_y: Pixels,
    /// Scroll the caret into view at the next paint, after an edit or a move.
    autoscroll: bool,
    /// Where Up and Down aim, kept across a run of them so the caret does not drift left.
    goal_x: Option<Pixels>,
    is_selecting: bool,
    caret_visible: bool,
    blink: Option<Task<()>>,
    last_layout: Option<Rc<Layout>>,
    last_bounds: Option<Bounds<Pixels>>,
    _subscriptions: [Subscription; 2],
}

impl RichEditor {
    pub(crate) fn init(cx: &mut App) {
        let context = Some(CONTEXT);
        keys::bind(
            [
                shared("backspace", Backspace, context),
                shared("shift-backspace", Backspace, context),
                shared("delete", Delete, context),
                mac("alt-backspace", DeleteWordLeft, context),
                mac("alt-delete", DeleteWordRight, context),
                mac("cmd-backspace", DeleteToLineStart, context),
                mac("cmd-delete", DeleteToLineEnd, context),
                mac("ctrl-k", DeleteToLineEnd, context),
                shared("left", Left, context),
                shared("right", Right, context),
                shared("up", Up, context),
                shared("down", Down, context),
                mac("alt-left", WordLeft, context),
                mac("alt-right", WordRight, context),
                mac("cmd-left", LineStart, context),
                shared("home", LineStart, context),
                mac("ctrl-a", LineStart, context),
                mac("cmd-right", LineEnd, context),
                shared("end", LineEnd, context),
                mac("ctrl-e", LineEnd, context),
                mac("cmd-up", DocStart, context),
                mac("cmd-down", DocEnd, context),
                shared("shift-left", SelectLeft, context),
                shared("shift-right", SelectRight, context),
                shared("shift-up", SelectUp, context),
                shared("shift-down", SelectDown, context),
                mac("alt-shift-left", SelectWordLeft, context),
                mac("alt-shift-right", SelectWordRight, context),
                mac("cmd-shift-left", SelectToLineStart, context),
                shared("shift-home", SelectToLineStart, context),
                mac("cmd-shift-right", SelectToLineEnd, context),
                shared("shift-end", SelectToLineEnd, context),
                mac("cmd-shift-up", SelectToDocStart, context),
                mac("cmd-shift-down", SelectToDocEnd, context),
                shared("secondary-a", SelectAll, context),
                shared("enter", Newline, context),
                shared("shift-enter", Newline, context),
                shared("tab", Indent, context),
                shared("shift-tab", Outdent, context),
                shared("secondary-b", Bold, context),
                shared("secondary-i", Italic, context),
                shared("secondary-u", Underline, context),
                shared("secondary-shift-x", Strikethrough, context),
                shared("secondary-alt-1", Heading1, context),
                shared("secondary-alt-2", Heading2, context),
                shared("secondary-alt-0", BodyText, context),
                shared("secondary-shift-8", BulletList, context),
                shared("secondary-shift-7", NumberedList, context),
                shared("secondary-shift-9", Quote, context),
                shared("secondary-k", Link, context),
                shared("secondary-\\", ClearFormatting, context),
                shared("secondary-z", Undo, context),
                shared("secondary-shift-z", Redo, context),
                shared("secondary-c", Copy, context),
                shared("secondary-x", Cut, context),
                shared("secondary-v", Paste, context),
                mac("ctrl-cmd-space", ShowCharacterPalette, context),
                other("ctrl-backspace", DeleteWordLeft, context),
                other("ctrl-delete", DeleteWordRight, context),
                other("ctrl-left", WordLeft, context),
                other("ctrl-right", WordRight, context),
                other("ctrl-shift-left", SelectWordLeft, context),
                other("ctrl-shift-right", SelectWordRight, context),
                other("ctrl-home", DocStart, context),
                other("ctrl-end", DocEnd, context),
                other("ctrl-shift-home", SelectToDocStart, context),
                other("ctrl-shift-end", SelectToDocEnd, context),
                other("ctrl-y", Redo, context),
            ],
            cx,
        );
    }

    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let subscriptions = [
            cx.on_focus(&focus_handle, window, |this, _, cx| this.restart_blink(cx)),
            cx.on_blur(&focus_handle, window, |this, _, cx| {
                this.blink = None;
                this.is_selecting = false;
                cx.notify();
            }),
        ];
        Self {
            focus_handle,
            body: Body::default(),
            scroll_y: px(0.),
            autoscroll: false,
            goal_x: None,
            is_selecting: false,
            caret_visible: true,
            blink: None,
            last_layout: None,
            last_bounds: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn doc(&self) -> &RichDoc {
        self.body.doc()
    }

    /// Starts over with another document, and forgets the undo history of the old one.
    pub(crate) fn set_doc(&mut self, doc: RichDoc, window: &mut Window, cx: &mut Context<Self>) {
        self.body = Body::new(doc);
        self.scroll_y = px(0.);
        self.goal_x = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// Swaps the signature in the message, which can be undone.
    pub(crate) fn set_signature(
        &mut self,
        signature: Option<&RichDoc>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(window, cx, |body, now| body.set_signature(signature, now));
    }

    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK_INTERVAL).await;
                let blinked = this.update(cx, |this, cx| {
                    this.caret_visible = !this.caret_visible;
                    cx.notify();
                });
                if blinked.is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn now(cx: &App) -> Instant {
        cx.background_executor().now()
    }

    /// Call after anything that moves the caret or changes the text.
    fn changed(&mut self, text_changed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if text_changed {
            cx.emit(RichEditorEvent::Changed);
            window.notify_text_input_changed(&self.focus_handle);
        } else {
            window.notify_text_selection_changed(&self.focus_handle);
        }
        self.goal_x = None;
        self.autoscroll = true;
        if self.focus_handle.is_focused(window) {
            self.restart_blink(cx);
        }
        cx.notify();
    }

    fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Body, Instant),
    ) {
        let now = Self::now(cx);
        change(&mut self.body, now);
        self.changed(true, window, cx);
    }

    fn move_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.body.select_with(|editing| editing.move_to(offset));
        self.changed(false, window, cx);
    }

    fn select_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.body.select_with(|editing| editing.select_to(offset));
        self.changed(false, window, cx);
    }

    fn caret(&self) -> usize {
        self.body.editing().caret()
    }

    fn len(&self) -> usize {
        self.body.editing().text().len()
    }

    /// The selection if there is one, else the text from the caret to `offset`.
    fn delete_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.body.editing().selection();
        let range = if selection.is_empty() {
            let caret = self.caret();
            caret.min(offset)..caret.max(offset)
        } else {
            selection
        };
        if !range.is_empty() {
            self.edit(window, cx, |body, now| body.delete(range, now));
        }
    }

    /// The start or end of the wrapped line holding `offset`, or of its block before the
    /// first paint.
    fn line_edge(&self, offset: usize, end: bool) -> usize {
        let bounds = match &self.last_layout {
            Some(layout) => layout.line_bounds(offset),
            None => {
                let doc = self.body.doc();
                let (index, _) = doc.locate(offset);
                let start = doc.block_start(index);
                start..start + doc.blocks[index].len()
            }
        };
        if end { bounds.end } else { bounds.start }
    }

    /// The offset a line up or down from the caret, keeping to the column of the first move.
    fn vertical(&mut self, down: bool) -> usize {
        let caret = self.caret();
        let Some(layout) = self.last_layout.clone() else {
            return if down { self.len() } else { 0 };
        };
        let x = *self.goal_x.get_or_insert_with(|| layout.caret(caret).0.x);
        layout
            .offset_beside(caret, x, down)
            .unwrap_or(if down { self.len() } else { 0 })
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(window, cx, Body::backspace);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.body.editing().next_grapheme(self.caret());
        self.delete_to(offset, window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.body.editing().previous_word(self.caret());
        self.delete_to(offset, window, cx);
    }

    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.body.editing().next_word(self.caret());
        self.delete_to(offset, window, cx);
    }

    fn delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.line_edge(self.caret(), false);
        self.delete_to(offset, window, cx);
    }

    fn delete_to_line_end(
        &mut self,
        _: &DeleteToLineEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.line_edge(self.caret(), true);
        self.delete_to(offset, window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.body.editing().selection();
        let offset = if selection.is_empty() {
            self.body.editing().previous_grapheme(selection.start)
        } else {
            selection.start
        };
        self.move_to(offset, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.body.editing().selection();
        let offset = if selection.is_empty() {
            self.body.editing().next_grapheme(selection.end)
        } else {
            selection.end
        };
        self.move_to(offset, window, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.vertical(false);
        let goal = self.goal_x;
        self.move_to(offset, window, cx);
        self.goal_x = goal;
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.vertical(true);
        let goal = self.goal_x;
        self.move_to(offset, window, cx);
        self.goal_x = goal;
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.body.editing().selection().start;
        let offset = self.body.editing().previous_word(start);
        self.move_to(offset, window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.body.editing().selection().end;
        let offset = self.body.editing().next_word(end);
        self.move_to(offset, window, cx);
    }

    fn line_start(&mut self, _: &LineStart, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.line_edge(self.caret(), false);
        self.move_to(offset, window, cx);
    }

    fn line_end(&mut self, _: &LineEnd, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.line_edge(self.caret(), true);
        self.move_to(offset, window, cx);
    }

    fn doc_start(&mut self, _: &DocStart, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn doc_end(&mut self, _: &DocEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.len(), window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.body.editing().previous_grapheme(self.caret());
        self.select_to(offset, window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.body.editing().next_grapheme(self.caret());
        self.select_to(offset, window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.vertical(false);
        let goal = self.goal_x;
        self.select_to(offset, window, cx);
        self.goal_x = goal;
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.vertical(true);
        let goal = self.goal_x;
        self.select_to(offset, window, cx);
        self.goal_x = goal;
    }

    fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.body.editing().previous_word(self.caret());
        self.select_to(offset, window, cx);
    }

    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.body.editing().next_word(self.caret());
        self.select_to(offset, window, cx);
    }

    fn select_to_line_start(
        &mut self,
        _: &SelectToLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.line_edge(self.caret(), false);
        self.select_to(offset, window, cx);
    }

    fn select_to_line_end(
        &mut self,
        _: &SelectToLineEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.line_edge(self.caret(), true);
        self.select_to(offset, window, cx);
    }

    fn select_to_doc_start(
        &mut self,
        _: &SelectToDocStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(0, window, cx);
    }

    fn select_to_doc_end(
        &mut self,
        _: &SelectToDocEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.len(), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.body.select_with(|editing| editing.select_all());
        self.changed(false, window, cx);
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(window, cx, Body::newline);
    }

    fn indent(&mut self, _: &Indent, window: &mut Window, cx: &mut Context<Self>) {
        self.change_depth(1, window, cx);
    }

    fn outdent(&mut self, _: &Outdent, window: &mut Window, cx: &mut Context<Self>) {
        self.change_depth(-1, window, cx);
    }

    /// Outside a list, Tab and Shift-Tab go on to the window, to move between fields.
    fn change_depth(&mut self, delta: i8, window: &mut Window, cx: &mut Context<Self>) {
        if self.body.indent(delta, Self::now(cx)) {
            self.changed(true, window, cx);
        } else {
            cx.propagate();
        }
    }

    /// Whether the caret, or all of the selection, has this format.
    pub(crate) fn has_format(&self, format: Format) -> bool {
        self.body.has_format(format)
    }

    pub(crate) fn toggle_format(
        &mut self,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match format {
            Format::Mark(mark) => self.toggle_mark(mark, window, cx),
            Format::Kind(kind) => self.toggle_kind(kind, window, cx),
            Format::Link => self.link(&Link, window, cx),
        }
    }

    fn toggle_mark(&mut self, mark: Marks, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(window, cx, |body, now| body.toggle_mark(mark, now));
    }

    fn bold(&mut self, _: &Bold, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_mark(Marks::BOLD, window, cx);
    }

    fn italic(&mut self, _: &Italic, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_mark(Marks::ITALIC, window, cx);
    }

    fn underline(&mut self, _: &Underline, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_mark(Marks::UNDERLINE, window, cx);
    }

    fn strikethrough(&mut self, _: &Strikethrough, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_mark(Marks::STRIKE, window, cx);
    }

    fn toggle_kind(&mut self, kind: BlockKind, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(window, cx, |body, now| body.toggle_kind(kind, now));
    }

    fn heading_1(&mut self, _: &Heading1, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_kind(BlockKind::Heading1, window, cx);
    }

    fn heading_2(&mut self, _: &Heading2, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_kind(BlockKind::Heading2, window, cx);
    }

    fn body_text(&mut self, _: &BodyText, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_kind(BlockKind::Paragraph, window, cx);
    }

    fn bullet_list(&mut self, _: &BulletList, window: &mut Window, cx: &mut Context<Self>) {
        let kind = BlockKind::ListItem {
            ordered: false,
            depth: 0,
        };
        self.toggle_kind(kind, window, cx);
    }

    fn numbered_list(&mut self, _: &NumberedList, window: &mut Window, cx: &mut Context<Self>) {
        let kind = BlockKind::ListItem {
            ordered: true,
            depth: 0,
        };
        self.toggle_kind(kind, window, cx);
    }

    fn quote(&mut self, _: &Quote, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_kind(BlockKind::Quote, window, cx);
    }

    fn link(&mut self, _: &Link, window: &mut Window, cx: &mut Context<Self>) {
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        self.edit(window, cx, |body, now| {
            body.toggle_link(clipboard.as_deref(), now);
        });
    }

    fn clear_formatting(
        &mut self,
        _: &ClearFormatting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(window, cx, Body::clear_formatting);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.body.undo() {
            self.changed(true, window, cx);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.body.redo() {
            self.changed(true, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.body.editing().selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.body.editing().selection();
        if !selection.is_empty() {
            let selected = self.body.editing().selected_text().to_owned();
            cx.write_to_clipboard(ClipboardItem::new_string(selected));
            self.edit(window, cx, |body, now| body.delete(selection, now));
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.edit(window, cx, |body, now| body.paste(&text, now));
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        let offset = self.offset_at(event.position);
        match event.click_count {
            0 | 1 => {
                self.is_selecting = true;
                if event.modifiers.shift {
                    self.select_to(offset, window, cx);
                } else if self.is_below_text(event.position) {
                    let end = self.body.message_end();
                    self.move_to(end, window, cx);
                } else {
                    self.move_to(offset, window, cx);
                }
            }
            2 => {
                self.body
                    .select_with(|editing| editing.select_word_at(offset));
                self.changed(false, window, cx);
            }
            _ => {
                let doc = self.body.doc();
                let (index, _) = doc.locate(offset);
                let start = doc.block_start(index);
                let block = start..start + doc.blocks[index].len();
                self.body
                    .select_with(|editing| editing.select(block, false));
                self.changed(false, window, cx);
            }
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            let offset = self.offset_at(event.position);
            self.select_to(offset, window, cx);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_y -= event.delta.pixel_delta(SCROLL_LINE).y;
        cx.notify();
    }

    /// Turns a window position into a content position, past the scroll.
    fn to_content(&self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        let bounds = self.last_bounds?;
        Some(point(
            position.x - bounds.left(),
            position.y - bounds.top() + self.scroll_y,
        ))
    }

    fn is_below_text(&self, position: Point<Pixels>) -> bool {
        match (&self.last_layout, self.to_content(position)) {
            (Some(layout), Some(at)) => layout.is_below_text(at),
            _ => false,
        }
    }

    fn offset_at(&self, position: Point<Pixels>) -> usize {
        match (&self.last_layout, self.to_content(position)) {
            (Some(layout), Some(at)) => layout.offset_at(at).min(self.len()),
            _ => self.caret(),
        }
    }
}

impl EntityInputHandler for RichEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let editing = self.body.editing();
        let range = editing.range_from_utf16(&range_utf16);
        adjusted.replace(editing.range_to_utf16(&range));
        Some(editing.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let editing = self.body.editing();
        Some(UTF16Selection {
            range: editing.range_to_utf16(&editing.selection()),
            reversed: editing.is_reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.body.editing().range_from_utf16(&range_utf16);
        self.body
            .select_with(|editing| editing.select(range, false));
        self.changed(false, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.body.editing().to_utf16(self.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let editing = self.body.editing();
        editing.marked().map(|range| editing.range_to_utf16(&range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.body.unmark();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|range| self.body.editing().range_from_utf16(&range));
        self.edit(window, cx, |body, now| body.type_text(range, new_text, now));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|range| self.body.editing().range_from_utf16(&range));
        self.edit(window, cx, |body, now| {
            body.mark_text(range, new_text, new_selected_range_utf16, now);
        });
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.last_layout.as_ref()?;
        let range = self.body.editing().range_from_utf16(&range_utf16);
        let (start, height) = layout.caret(range.start);
        let (end, _) = layout.caret(range.end);
        let width = if end.y == start.y {
            end.x - start.x
        } else {
            px(0.)
        };
        let origin = point(bounds.left(), bounds.top() - self.scroll_y);
        Some(Bounds::new(start + origin, size(width, height)))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.last_bounds?.localize(&position)?;
        Some(self.body.editing().to_utf16(self.offset_at(position)))
    }
}

impl Focusable for RichEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RichEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .size_full()
            .px_4()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_line_start))
            .on_action(cx.listener(Self::delete_to_line_end))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::line_start))
            .on_action(cx.listener(Self::line_end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_to_line_start))
            .on_action(cx.listener(Self::select_to_line_end))
            .on_action(cx.listener(Self::select_to_doc_start))
            .on_action(cx.listener(Self::select_to_doc_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::bold))
            .on_action(cx.listener(Self::italic))
            .on_action(cx.listener(Self::underline))
            .on_action(cx.listener(Self::strikethrough))
            .on_action(cx.listener(Self::heading_1))
            .on_action(cx.listener(Self::heading_2))
            .on_action(cx.listener(Self::body_text))
            .on_action(cx.listener(Self::bullet_list))
            .on_action(cx.listener(Self::numbered_list))
            .on_action(cx.listener(Self::quote))
            .on_action(cx.listener(Self::link))
            .on_action(cx.listener(Self::clear_formatting))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(EditorElement {
                editor: cx.entity(),
            })
    }
}

#[cfg(test)]
mod tests;
