//! A single-line text field, used for addresses and the subject in the compose window.
//!
//! The work is split in four:
//! - `editing.rs` holds the text, the selection and the caret rules, with no GPUI in it.
//! - This file is the GPUI view: it turns keys, mouse and input-method calls into changes to
//!   that state, and tells the owner through `TextInputEvent`.
//! - `history.rs` keeps the steps for undo and redo.
//! - `element.rs` draws the field: the text, the selection, the caret and the sideways scroll.
//!
//! Key bindings live in `TextInput::init` and only apply inside the "TextInput" key context,
//! so they never take over app-wide shortcuts while another view has focus.
//!
//! Positions are byte offsets into the UTF-8 text everywhere, except in the
//! `EntityInputHandler` methods, where macOS speaks UTF-16 and each call converts.

pub(super) mod editing;
mod element;
pub(super) mod history;

use std::ops::Range;
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ShapedLine, SharedString,
    Styled, Subscription, Task, UTF16Selection, Window, actions, div, point, px,
};

use crate::actions::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use crate::keys::{self, mac, other, shared};
use editing::Editing;
use element::TextElement;
use history::{EditKind, History};

const CONTEXT: &str = "TextInput";
const BLINK_INTERVAL: Duration = Duration::from_millis(500);

actions!(
    text_input,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToStart,
        DeleteToEnd,
        Left,
        Right,
        WordLeft,
        WordRight,
        Up,
        Down,
        Home,
        End,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectToStart,
        SelectToEnd,
        Submit,
        ShowCharacterPalette,
    ]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextInputEvent {
    Changed,
    Submitted,
    Blurred,
}

pub(crate) struct TextInput {
    focus_handle: FocusHandle,
    editing: Editing,
    history: History<Editing>,
    placeholder: SharedString,
    quiet_placeholder: bool,
    scroll_x: Pixels,
    is_selecting: bool,
    caret_visible: bool,
    blink: Option<Task<()>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl TextInput {
    pub(crate) fn init(cx: &mut App) {
        let context = Some(CONTEXT);
        keys::bind(
            [
                shared("backspace", Backspace, context),
                shared("shift-backspace", Backspace, context),
                shared("delete", Delete, context),
                mac("alt-backspace", DeleteWordLeft, context),
                mac("alt-delete", DeleteWordRight, context),
                mac("cmd-backspace", DeleteToStart, context),
                mac("cmd-delete", DeleteToEnd, context),
                mac("ctrl-k", DeleteToEnd, context),
                shared("left", Left, context),
                shared("right", Right, context),
                mac("alt-left", WordLeft, context),
                mac("alt-right", WordRight, context),
                shared("home", Home, context),
                mac("cmd-left", Home, context),
                shared("up", Up, context),
                mac("ctrl-a", Home, context),
                shared("end", End, context),
                mac("cmd-right", End, context),
                shared("down", Down, context),
                mac("ctrl-e", End, context),
                shared("shift-left", SelectLeft, context),
                shared("shift-right", SelectRight, context),
                mac("alt-shift-left", SelectWordLeft, context),
                mac("alt-shift-right", SelectWordRight, context),
                shared("shift-home", SelectToStart, context),
                mac("cmd-shift-left", SelectToStart, context),
                shared("shift-up", SelectToStart, context),
                shared("shift-end", SelectToEnd, context),
                mac("cmd-shift-right", SelectToEnd, context),
                shared("shift-down", SelectToEnd, context),
                shared("secondary-a", SelectAll, context),
                shared("secondary-c", Copy, context),
                shared("secondary-x", Cut, context),
                shared("secondary-v", Paste, context),
                shared("secondary-z", Undo, context),
                shared("secondary-shift-z", Redo, context),
                shared("enter", Submit, context),
                mac("ctrl-cmd-space", ShowCharacterPalette, context),
                other("ctrl-backspace", DeleteWordLeft, context),
                other("ctrl-delete", DeleteWordRight, context),
                other("ctrl-left", WordLeft, context),
                other("ctrl-right", WordRight, context),
                other("ctrl-shift-left", SelectWordLeft, context),
                other("ctrl-shift-right", SelectWordRight, context),
                other("ctrl-home", Home, context),
                other("ctrl-end", End, context),
                other("ctrl-shift-home", SelectToStart, context),
                other("ctrl-shift-end", SelectToEnd, context),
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
                cx.emit(TextInputEvent::Blurred);
                cx.notify();
            }),
        ];
        Self {
            focus_handle,
            editing: Editing::default(),
            history: History::default(),
            placeholder: SharedString::default(),
            quiet_placeholder: false,
            scroll_x: px(0.),
            is_selecting: false,
            caret_visible: true,
            blink: None,
            last_layout: None,
            last_bounds: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Draws the placeholder smaller and fainter than the text that replaces it.
    pub(crate) fn quiet_placeholder(mut self) -> Self {
        self.quiet_placeholder = true;
        self
    }

    pub(crate) fn set_placeholder(&mut self, placeholder: SharedString, cx: &mut Context<Self>) {
        self.placeholder = placeholder;
        cx.notify();
    }

    pub(crate) fn text(&self) -> &str {
        self.editing.text()
    }

    /// Replaces the text and puts the caret at its end, without a `Changed` event or a way to
    /// undo it.
    pub(crate) fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let end = text.len();
        self.editing.reset(text, end..end, false);
        self.history = History::default();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// Whether an input method is still composing part of the text.
    pub(crate) fn is_composing(&self) -> bool {
        self.editing.marked().is_some()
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

    fn selection_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history.end_step();
        window.notify_text_selection_changed(&self.focus_handle);
        if self.focus_handle.is_focused(window) {
            self.restart_blink(cx);
        }
        cx.notify();
    }

    fn record(&mut self, kind: EditKind, cx: &App) {
        let now = cx.background_executor().now();
        self.history.record(kind, now, || self.editing.clone());
    }

    fn restore(&mut self, editing: Editing, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = editing;
        self.editing.unmark();
        self.text_changed(window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.history.undo(self.editing.clone()) {
            self.restore(before, window, cx);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(after) = self.history.redo(self.editing.clone()) {
            self.restore(after, window, cx);
        }
    }

    fn edit(
        &mut self,
        kind: EditKind,
        range: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.record(kind, cx);
        self.editing.replace(range, new_text);
        self.text_changed(window, cx);
    }

    fn text_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus_handle);
        if self.focus_handle.is_focused(window) {
            self.restart_blink(cx);
        }
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editing.move_to(offset);
        self.selection_changed(window, cx);
    }

    fn select_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editing.select_to(offset);
        self.selection_changed(window, cx);
    }

    /// The selection if there is one, else the text from the caret to `offset`.
    fn deletion(&self, offset: usize) -> Range<usize> {
        let selection = self.editing.selection();
        if !selection.is_empty() {
            return selection;
        }
        let caret = self.editing.caret();
        caret.min(offset)..caret.max(offset)
    }

    fn delete_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.deletion(offset);
        if !range.is_empty() {
            self.edit(EditKind::Deleting, Some(range), "", window, cx);
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.editing.previous_grapheme(self.editing.caret());
        self.delete_to(offset, window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.editing.next_grapheme(self.editing.caret());
        self.delete_to(offset, window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.editing.previous_word(self.editing.caret());
        self.delete_to(offset, window, cx);
    }

    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.editing.next_word(self.editing.caret());
        self.delete_to(offset, window, cx);
    }

    fn delete_to_start(&mut self, _: &DeleteToStart, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(0, window, cx);
    }

    fn delete_to_end(&mut self, _: &DeleteToEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.editing.text().len(), window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.editing.selection();
        let offset = if selection.is_empty() {
            self.editing.previous_grapheme(selection.start)
        } else {
            selection.start
        };
        self.move_to(offset, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.editing.selection();
        let offset = if selection.is_empty() {
            self.editing.next_grapheme(selection.end)
        } else {
            selection.end
        };
        self.move_to(offset, window, cx);
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.editing.previous_word(self.editing.selection().start);
        self.move_to(offset, window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.editing.next_word(self.editing.selection().end);
        self.move_to(offset, window, cx);
    }

    // On one line, Up and Down go to its ends. They are actions of their own so that a list
    // of suggestions can take them over.
    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.editing.text().len(), window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.editing.text().len(), window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.editing.previous_grapheme(self.editing.caret());
        self.select_to(offset, window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.editing.next_grapheme(self.editing.caret());
        self.select_to(offset, window, cx);
    }

    fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.editing.previous_word(self.editing.caret());
        self.select_to(offset, window, cx);
    }

    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.editing.next_word(self.editing.caret());
        self.select_to(offset, window, cx);
    }

    fn select_to_start(&mut self, _: &SelectToStart, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, window, cx);
    }

    fn select_to_end(&mut self, _: &SelectToEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.editing.text().len(), window, cx);
    }

    pub(crate) fn select_all(
        &mut self,
        _: &SelectAll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing.select_all();
        self.selection_changed(window, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.editing.selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.editing.selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
            self.edit(EditKind::Step, None, "", window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let one_line = text.lines().collect::<Vec<_>>().join(" ");
            self.edit(EditKind::Step, None, &one_line, window, cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Submitted);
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
                } else {
                    self.move_to(offset, window, cx);
                }
            }
            2 => {
                self.editing.select_word_at(offset);
                self.selection_changed(window, cx);
            }
            _ => {
                self.editing.select_all();
                self.selection_changed(window, cx);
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

    fn offset_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds, self.last_layout.as_ref()) else {
            return self.editing.caret();
        };
        if self.editing.text().is_empty() {
            return 0;
        }
        if line.text.as_ref() != self.editing.text() {
            return self.editing.caret();
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll_x)
    }

    /// Where the byte `offset` is drawn, or the field's left edge while it shows only the
    /// placeholder.
    fn x_for(&self, offset: usize, bounds: Bounds<Pixels>) -> Option<Pixels> {
        let line = self.last_layout.as_ref()?;
        let x = if self.editing.text().is_empty() {
            px(0.)
        } else if line.text.as_ref() == self.editing.text() {
            line.x_for_index(offset)
        } else {
            return None;
        };
        Some(bounds.left() + x - self.scroll_x)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.editing.range_from_utf16(&range_utf16);
        adjusted.replace(self.editing.range_to_utf16(&range));
        Some(self.editing.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.editing.range_to_utf16(&self.editing.selection()),
            reversed: self.editing.is_reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.editing.range_from_utf16(&range_utf16);
        self.editing.select(range, false);
        self.selection_changed(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.editing.to_utf16(self.editing.text().len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.editing
            .marked()
            .map(|range| self.editing.range_to_utf16(&range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing.unmark();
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
        let range = range_utf16.map(|range| self.editing.range_from_utf16(&range));
        self.edit(EditKind::Typing, range, new_text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|range| self.editing.range_from_utf16(&range));
        self.record(EditKind::Typing, cx);
        self.editing
            .replace_and_mark(range, new_text, new_selected_range_utf16);
        self.text_changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.editing.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(self.x_for(range.start, bounds)?, bounds.top()),
            point(self.x_for(range.end, bounds)?, bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.last_bounds?.localize(&position)?;
        Some(self.editing.to_utf16(self.offset_at(position)))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .overflow_hidden()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_start))
            .on_action(cx.listener(Self::delete_to_end))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_to_start))
            .on_action(cx.listener(Self::select_to_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(TextElement { input: cx.entity() })
    }
}

#[cfg(test)]
mod tests;
