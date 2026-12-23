//! Tests that drive a real `RichEditor` in a test window with simulated keys and typing, to
//! check that the shortcuts, line moves, wrapping and scrolling work together. The editing
//! rules are tested on their own in `body.rs` and in core.

use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, Focusable as _, IntoElement, Modifiers,
    OperatingSystem, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, div, point, px,
};
use paperplane_core::{BlockKind, Marks, RichDoc};

use super::RichEditor;
use crate::test_support::run_on;
use crate::theme::Theme;

struct Host {
    editor: Entity<RichEditor>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(240.)).h(px(120.)).child(self.editor.clone())
    }
}

fn focused_editor(cx: &mut TestAppContext) -> (Entity<RichEditor>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::light());
        RichEditor::init(cx);
    });
    let (host, cx) = cx.add_window_view(|window, cx| Host {
        editor: cx.new(|cx| RichEditor::new(window, cx)),
    });
    let editor = host.read_with(cx, |host, _| host.editor.clone());
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&editor.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    (editor, cx)
}

fn text(editor: &Entity<RichEditor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.body.editing().text().to_owned())
}

fn kinds(editor: &Entity<RichEditor>, cx: &mut VisualTestContext) -> Vec<BlockKind> {
    editor.read_with(cx, |editor, _| {
        editor.body.doc().blocks.iter().map(|b| b.kind).collect()
    })
}

fn caret(editor: &Entity<RichEditor>, cx: &mut VisualTestContext) -> usize {
    editor.read_with(cx, |editor, _| editor.caret())
}

fn has_mark(
    editor: &Entity<RichEditor>,
    range: std::ops::Range<usize>,
    mark: Marks,
    cx: &mut VisualTestContext,
) -> bool {
    editor.read_with(cx, |editor, _| editor.body.doc().has_mark(&range, mark))
}

#[gpui::test]
fn typed_prefixes_and_enter_build_blocks(cx: &mut TestAppContext) {
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("# Plan");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("- ship");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("test");
    cx.simulate_keystrokes("enter enter");
    cx.simulate_input("Thanks");
    assert_eq!(text(&editor, cx), "Plan\nship\ntest\nThanks");
    let bullet = BlockKind::ListItem {
        ordered: false,
        depth: 0,
    };
    assert_eq!(
        kinds(&editor, cx),
        [BlockKind::Heading1, bullet, bullet, BlockKind::Paragraph]
    );
}

#[gpui::test]
fn format_shortcuts_apply_and_undo(cx: &mut TestAppContext) {
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("hello");
    cx.simulate_keystrokes("secondary-a secondary-b secondary-i");
    assert!(has_mark(&editor, 0..5, Marks::BOLD.with(Marks::ITALIC), cx));
    cx.simulate_keystrokes("secondary-z");
    assert!(has_mark(&editor, 0..5, Marks::BOLD, cx));
    assert!(!has_mark(&editor, 0..5, Marks::ITALIC, cx));
    cx.simulate_keystrokes("secondary-shift-z secondary-\\");
    assert!(!has_mark(&editor, 0..5, Marks::BOLD, cx));
    cx.simulate_keystrokes("secondary-alt-2");
    assert_eq!(kinds(&editor, cx), [BlockKind::Heading2]);
    cx.simulate_keystrokes("secondary-alt-0");
    assert_eq!(kinds(&editor, cx), [BlockKind::Paragraph]);
}

#[gpui::test]
fn a_mark_with_no_selection_styles_what_comes_next(cx: &mut TestAppContext) {
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("a ");
    cx.simulate_keystrokes("secondary-u");
    cx.simulate_input("b");
    cx.simulate_keystrokes("secondary-u");
    cx.simulate_input(" c");
    assert!(has_mark(&editor, 2..3, Marks::UNDERLINE, cx));
    assert!(!has_mark(&editor, 3..5, Marks::UNDERLINE, cx));
}

#[gpui::test]
fn list_keys_toggle_lists_and_change_depth(cx: &mut TestAppContext) {
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("one");
    cx.simulate_keystrokes("secondary-shift-7 tab tab");
    assert_eq!(
        kinds(&editor, cx),
        [BlockKind::ListItem {
            ordered: true,
            depth: 2
        }]
    );
    cx.simulate_keystrokes("shift-tab secondary-shift-8");
    assert_eq!(
        kinds(&editor, cx),
        [BlockKind::ListItem {
            ordered: false,
            depth: 1
        }]
    );
    cx.simulate_keystrokes("secondary-shift-9");
    assert_eq!(kinds(&editor, cx), [BlockKind::Quote]);
}

#[gpui::test]
fn pasting_an_address_over_a_selection_links_it(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("read the docs");
    cx.simulate_keystrokes("alt-shift-left");
    cx.write_to_clipboard(ClipboardItem::new_string("https://example.com".into()));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(text(&editor, cx), "read the docs");
    let link = editor.read_with(cx, |editor, _| editor.body.doc().link_at(10));
    assert_eq!(link, Some((9..13, "https://example.com".to_owned())));
    cx.simulate_keystrokes("secondary-k");
    let link = editor.read_with(cx, |editor, _| editor.body.doc().link_at(10));
    assert_eq!(link, None);
}

#[gpui::test]
fn up_and_down_move_between_lines_and_wrapped_rows(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    cx.run_until_parked();
    cx.simulate_keystrokes("up");
    assert_eq!(caret(&editor, cx), 3);
    cx.simulate_keystrokes("up");
    assert_eq!(caret(&editor, cx), 0);
    cx.simulate_keystrokes("down down");
    assert_eq!(caret(&editor, cx), 7);

    cx.simulate_keystrokes("enter");
    cx.simulate_input(&"word ".repeat(20));
    cx.run_until_parked();
    let rows = editor.read_with(cx, |editor, _| {
        let layout = editor.last_layout.as_ref().unwrap();
        layout.blocks[2]
            .line
            .as_ref()
            .unwrap()
            .wrap_boundaries()
            .len()
    });
    assert!(rows > 0, "a long paragraph wraps");
    let end = caret(&editor, cx);
    cx.simulate_keystrokes("up");
    let above = caret(&editor, cx);
    assert!((8..end).contains(&above), "{above} is on the row above");
    cx.simulate_keystrokes("cmd-left");
    let start = caret(&editor, cx);
    assert!(
        start > 8 && start <= above,
        "{start} starts the wrapped row"
    );
}

#[gpui::test]
fn the_caret_stays_in_view_as_lines_are_added(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    let (editor, cx) = focused_editor(cx);
    for line in 0..12 {
        cx.simulate_input(&format!("line {line}"));
        cx.simulate_keystrokes("enter");
    }
    cx.run_until_parked();
    let (scroll, height) = editor.read_with(cx, |editor, _| {
        (editor.scroll_y, editor.last_bounds.unwrap().size.height)
    });
    assert!(scroll > px(0.));
    let caret_y = editor.read_with(cx, |editor, _| {
        let layout = editor.last_layout.as_ref().unwrap();
        let (at, line) = layout.caret(editor.caret());
        at.y + line - editor.scroll_y
    });
    assert!(
        caret_y <= height,
        "caret bottom {caret_y:?} is past {height:?}"
    );
    cx.simulate_keystrokes("cmd-up");
    cx.run_until_parked();
    assert_eq!(editor.read_with(cx, |editor, _| editor.scroll_y), px(0.));
}

#[gpui::test]
fn the_caret_moves_and_clicks_around_a_signature(cx: &mut TestAppContext) {
    let (editor, cx) = focused_editor(cx);
    let signature = RichDoc::from_plain_text("Sam");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_signature(Some(&signature), window, cx);
        });
    });
    cx.simulate_input("Hi");
    assert_eq!(text(&editor, cx), "Hi\nSam");

    // Over the space between the two.
    cx.simulate_keystrokes("down");
    assert_eq!(caret(&editor, cx), 5);
    cx.simulate_keystrokes("up");
    assert_eq!(caret(&editor, cx), 2);

    // On the signature, and then on the empty space below it.
    let origin = editor.read_with(cx, |editor, _| editor.last_bounds.unwrap().origin);
    cx.simulate_click(origin + point(px(1.), px(50.)), Modifiers::none());
    assert_eq!(caret(&editor, cx), 3);
    cx.simulate_click(origin + point(px(1.), px(100.)), Modifiers::none());
    assert_eq!(caret(&editor, cx), 2);
}

#[gpui::test]
fn on_windows_ctrl_reaches_the_ends_of_the_message(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Windows, cx);
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("one two");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("three four");
    cx.simulate_keystrokes("ctrl-home");
    assert_eq!(caret(&editor, cx), 0);
    cx.simulate_keystrokes("ctrl-end");
    assert_eq!(caret(&editor, cx), 18);
    cx.simulate_keystrokes("ctrl-left");
    assert_eq!(caret(&editor, cx), 14);
    cx.simulate_keystrokes("ctrl-shift-home backspace");
    assert_eq!(text(&editor, cx), "four");
    cx.simulate_keystrokes("ctrl-z ctrl-end ctrl-backspace");
    assert_eq!(text(&editor, cx), "one two\nthree ");
}

#[gpui::test]
fn on_windows_ctrl_a_selects_all_and_ctrl_k_links(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Windows, cx);
    let (editor, cx) = focused_editor(cx);
    cx.simulate_input("docs");
    cx.write_to_clipboard(ClipboardItem::new_string("https://example.com".into()));
    cx.simulate_keystrokes("ctrl-a ctrl-k");
    assert_eq!(text(&editor, cx), "docs");
    let link = editor.read_with(cx, |editor, _| editor.body.doc().link_at(1));
    assert_eq!(link, Some((0..4, "https://example.com".to_owned())));
}
