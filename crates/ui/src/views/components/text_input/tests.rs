//! Tests that drive a real `TextInput` in a test window with simulated keys and typing, to
//! check that the key bindings, clipboard, events, scrolling and caret blink work together.
//! The rules for moving and selecting are tested on their own in `editing.rs`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, Focusable as _, IntoElement, OperatingSystem,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};

use super::{BLINK_INTERVAL, TextInput, TextInputEvent};
use crate::test_support::run_on;
use crate::theme::Theme;

struct Host {
    input: Entity<TextInput>,
    other: Entity<TextInput>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(120.))
            .child(self.input.clone())
            .child(self.other.clone())
    }
}

fn focused_input(
    cx: &mut TestAppContext,
) -> (Entity<TextInput>, Entity<TextInput>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::light());
        TextInput::init(cx);
    });
    let (host, cx) = cx.add_window_view(|window, cx| Host {
        input: cx.new(|cx| TextInput::new(window, cx)),
        other: cx.new(|cx| TextInput::new(window, cx)),
    });
    let (input, other) = host.read_with(cx, |host, _| (host.input.clone(), host.other.clone()));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&input.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    (input, other, cx)
}

fn text(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> String {
    input.read_with(cx, |input, _| input.text().to_owned())
}

fn selected(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> String {
    input.read_with(cx, |input, _| input.editing.selected_text().to_owned())
}

fn record_events(
    input: &Entity<TextInput>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<TextInputEvent>>> {
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(input, move |_, event, _| sink.borrow_mut().push(*event))
            .detach();
    });
    events
}

#[gpui::test]
fn undo_takes_back_a_run_of_typing_and_redo_brings_it_again(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input("hello");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.simulate_input(" world");
    cx.simulate_keystrokes("alt-backspace");
    assert_eq!(text(&input, cx), "hello ");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(text(&input, cx), "hello world");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(text(&input, cx), "hello");
    cx.simulate_keystrokes("secondary-z secondary-z");
    assert_eq!(text(&input, cx), "");
    cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(text(&input, cx), "hello");
    cx.simulate_input("!");
    cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(text(&input, cx), "hello!", "typing ends what can be redone");
}

#[gpui::test]
fn typed_text_lands_at_the_caret(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input("hello world");
    cx.simulate_keystrokes("alt-left left");
    cx.simulate_input(",");
    assert_eq!(text(&input, cx), "hello, world");
}

#[gpui::test]
fn word_and_line_deletes_follow_macos(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input("ana@studio.test bo");
    cx.simulate_keystrokes("alt-backspace");
    assert_eq!(text(&input, cx), "ana@studio.test ");
    cx.simulate_keystrokes("alt-backspace");
    assert_eq!(text(&input, cx), "ana@studio.");
    cx.simulate_keystrokes("cmd-left alt-delete");
    assert_eq!(text(&input, cx), "@studio.");
    cx.simulate_keystrokes("right ctrl-k");
    assert_eq!(text(&input, cx), "@");
    cx.simulate_keystrokes("cmd-left cmd-backspace");
    assert_eq!(text(&input, cx), "@");
    cx.simulate_keystrokes("cmd-backspace end cmd-backspace");
    assert_eq!(text(&input, cx), "");
}

#[gpui::test]
fn backspace_removes_a_whole_emoji(cx: &mut TestAppContext) {
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input("hi 👨‍👩‍👧");
    cx.simulate_keystrokes("backspace");
    assert_eq!(text(&input, cx), "hi ");
}

#[gpui::test]
fn shift_keys_select_and_typing_replaces_the_selection(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input("hello brave world");
    cx.simulate_keystrokes("alt-shift-left");
    assert_eq!(selected(&input, cx), "world");
    cx.simulate_keystrokes("alt-shift-left");
    assert_eq!(selected(&input, cx), "brave world");
    cx.simulate_input("there");
    assert_eq!(text(&input, cx), "hello there");
    cx.simulate_keystrokes("secondary-a");
    assert_eq!(selected(&input, cx), "hello there");
    cx.simulate_keystrokes("left shift-right shift-right");
    assert_eq!(selected(&input, cx), "he");
}

#[gpui::test]
fn copy_cut_and_paste_use_the_clipboard(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input("ana bo");
    cx.simulate_keystrokes("alt-shift-left secondary-x");
    assert_eq!(text(&input, cx), "ana ");
    cx.simulate_keystrokes("secondary-v secondary-v");
    assert_eq!(text(&input, cx), "ana bobo");

    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("one\r\ntwo\n".into())));
    cx.simulate_keystrokes("secondary-a secondary-v");
    assert_eq!(text(&input, cx), "one two");
}

#[gpui::test]
fn the_owner_hears_edits_enter_and_leaving(cx: &mut TestAppContext) {
    let (input, other, cx) = focused_input(cx);
    let events = record_events(&input, cx);
    cx.simulate_input("a");
    cx.simulate_keystrokes("left enter");
    cx.update(|window, cx| window.focus(&other.focus_handle(cx), cx));
    cx.run_until_parked();
    assert_eq!(
        *events.borrow(),
        [
            TextInputEvent::Changed,
            TextInputEvent::Submitted,
            TextInputEvent::Blurred,
        ]
    );
}

#[gpui::test]
fn a_long_line_scrolls_to_keep_the_caret_in_view(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input(&"word ".repeat(40));
    cx.run_until_parked();
    let (scroll_x, width) = input.read_with(cx, |input, _| {
        (input.scroll_x, input.last_bounds.unwrap().size.width)
    });
    assert!(scroll_x > px(0.));
    let caret_x = input.read_with(cx, |input, _| {
        let line = input.last_layout.as_ref().unwrap();
        line.x_for_index(input.editing.caret()) - input.scroll_x
    });
    assert!(caret_x <= width, "caret at {caret_x:?} is past {width:?}");

    cx.simulate_keystrokes("cmd-left");
    cx.run_until_parked();
    assert_eq!(input.read_with(cx, |input, _| input.scroll_x), px(0.));
}

#[gpui::test]
fn the_caret_blinks_only_while_focused(cx: &mut TestAppContext) {
    let (input, other, cx) = focused_input(cx);
    let visible = |cx: &mut VisualTestContext| input.read_with(cx, |input, _| input.caret_visible);
    assert!(visible(cx));
    cx.executor()
        .advance_clock(BLINK_INTERVAL + Duration::from_millis(1));
    assert!(!visible(cx));
    cx.simulate_input("a");
    assert!(visible(cx), "typing shows the caret again");

    cx.update(|window, cx| window.focus(&other.focus_handle(cx), cx));
    cx.run_until_parked();
    assert!(input.read_with(cx, |input, _| input.blink.is_none()));
}

#[gpui::test]
fn on_windows_ctrl_moves_selects_and_deletes_words(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Windows, cx);
    let (input, _, cx) = focused_input(cx);
    cx.simulate_input("hello brave world");
    cx.simulate_keystrokes("ctrl-backspace");
    assert_eq!(text(&input, cx), "hello brave ");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&input, cx), "hello brave world");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(text(&input, cx), "hello brave ");
    cx.simulate_keystrokes("ctrl-left ctrl-shift-left");
    assert_eq!(selected(&input, cx), "hello ");
    cx.simulate_keystrokes("ctrl-a");
    assert_eq!(selected(&input, cx), "hello brave ");
    cx.simulate_keystrokes("ctrl-home ctrl-shift-end");
    assert_eq!(selected(&input, cx), "hello brave ");
    cx.simulate_keystrokes("ctrl-c end ctrl-v");
    assert_eq!(text(&input, cx), "hello brave hello brave ");
    cx.simulate_keystrokes("home ctrl-delete");
    assert!(!text(&input, cx).starts_with("hello"));
}
