use gpui::{ClipboardItem, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use paperplane_core::NewMessage;

use super::*;
use crate::test_support::{
    click, core_with_mail, inbox_message, memory_core, start, wait_for_threads,
};

/// Holds the field at the top of the window, as a row of the compose window does. The window's
/// own root would stretch over all of it.
struct Host {
    field: Entity<RecipientInput>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex().size_full().child(self.field.clone())
    }
}

fn field(cx: &mut TestAppContext) -> (Entity<RecipientInput>, &mut VisualTestContext) {
    let (host, cx) = cx.add_window_view(|window, cx| Host {
        field: cx.new(|cx| RecipientInput::new("to", "Name or email", window, cx)),
    });
    let field = host.read_with(cx, |host, _| host.field.clone());
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&field.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    (field, cx)
}

fn plain_field(cx: &mut TestAppContext) -> (Entity<RecipientInput>, &mut VisualTestContext) {
    start(cx, memory_core());
    field(cx)
}

/// A field whose account has mail from these people, the later ones more recently.
async fn field_with_contacts<'a>(
    people: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<RecipientInput>, &'a mut VisualTestContext) {
    let messages: Vec<_> = people
        .iter()
        .enumerate()
        .map(|(index, from)| NewMessage {
            from_addr: (*from).to_owned(),
            ..inbox_message(&format!("m{index}"), &format!("t{index}"), "Hi")
        })
        .collect();
    let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
    let store = start(cx, core);
    wait_for_threads(cx, &store, people.len()).await;
    let account = store.read_with(cx, |store, _| store.selected_account().map(|a| a.id));
    let (field, cx) = field(cx);
    field.update(cx, |field, cx| field.set_account(account, cx));
    (field, cx)
}

async fn searched(field: &Entity<RecipientInput>, cx: &mut VisualTestContext) {
    cx.condition(field, |field, _| field.search.is_none()).await;
    cx.run_until_parked();
}

fn chips(field: &Entity<RecipientInput>, cx: &mut VisualTestContext) -> Vec<String> {
    field.read_with(cx, |field, _| {
        field.chips.iter().map(ToString::to_string).collect()
    })
}

fn text(field: &Entity<RecipientInput>, cx: &mut VisualTestContext) -> String {
    field.read_with(cx, |field, cx| field.input.read(cx).text().to_owned())
}

fn suggested(field: &Entity<RecipientInput>, cx: &mut VisualTestContext) -> Vec<String> {
    field.read_with(cx, |field, _| {
        let emails = field.suggestions.iter().map(|c| c.address.email.clone());
        emails.collect()
    })
}

#[gpui::test]
fn separators_enter_and_tab_make_chips(cx: &mut TestAppContext) {
    let (field, cx) = plain_field(cx);
    cx.simulate_input("ana@example.com, bo@example.com;");
    assert_eq!(text(&field, cx), "");
    cx.simulate_input("cy@example.com");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("not an address");
    cx.simulate_keystrokes("tab");
    assert_eq!(
        chips(&field, cx),
        [
            "ana@example.com",
            "bo@example.com",
            "cy@example.com",
            "not an address"
        ]
    );
}

#[gpui::test]
fn a_comma_in_a_quoted_name_is_part_of_it(cx: &mut TestAppContext) {
    let (field, cx) = plain_field(cx);
    cx.simulate_input("\"Ruiz, Ana\" <ana@example.com>,");
    assert_eq!(chips(&field, cx), ["\"Ruiz, Ana\" <ana@example.com>"]);
}

#[gpui::test]
fn leaving_the_field_makes_a_chip_but_switching_apps_does_not(cx: &mut TestAppContext) {
    let (field, cx) = plain_field(cx);
    cx.simulate_input("ana@exa");
    cx.deactivate_window();
    cx.run_until_parked();
    assert_eq!(text(&field, cx), "ana@exa");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_eq!(chips(&field, cx), ["ana@exa"]);
}

#[gpui::test]
fn pasting_a_list_makes_a_chip_for_each_address(cx: &mut TestAppContext) {
    let (field, cx) = plain_field(cx);
    cx.write_to_clipboard(ClipboardItem::new_string(
        "Ana <ana@example.com>, bo@example.com\ncy@example.com\n".into(),
    ));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(
        chips(&field, cx),
        ["Ana <ana@example.com>", "bo@example.com", "cy@example.com"]
    );
    cx.write_to_clipboard(ClipboardItem::new_string("dee".into()));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(text(&field, cx), "dee");
    assert_eq!(chips(&field, cx).len(), 3);
}

#[gpui::test]
fn backspace_selects_the_last_chip_then_removes_it(cx: &mut TestAppContext) {
    let (field, cx) = plain_field(cx);
    cx.simulate_input("ana@example.com,bo@example.com,x");
    cx.simulate_keystrokes("backspace backspace");
    assert_eq!(chips(&field, cx).len(), 2);
    cx.simulate_keystrokes("backspace");
    assert_eq!(chips(&field, cx), ["ana@example.com"]);
    // Typing lets go of a selected chip.
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("y");
    cx.simulate_keystrokes("backspace");
    assert_eq!(chips(&field, cx), ["ana@example.com"]);
}

#[gpui::test]
fn double_clicking_a_chip_turns_it_back_into_text(cx: &mut TestAppContext) {
    let (field, cx) = plain_field(cx);
    cx.simulate_input("Ana <ana@example>,bo@example.com,");
    cx.run_until_parked();
    let at = cx.debug_bounds("to-chip-0").unwrap().center();
    for click_count in 1..=2 {
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
        });
    }
    assert_eq!(chips(&field, cx), ["bo@example.com"]);
    assert_eq!(text(&field, cx), "Ana <ana@example>");
    cx.simulate_keystrokes("left");
    cx.simulate_input(".com");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        chips(&field, cx),
        ["bo@example.com", "Ana <ana@example.com>"]
    );
}

#[gpui::test]
fn a_long_list_scrolls_to_where_the_user_types(cx: &mut TestAppContext) {
    let (field, cx) = plain_field(cx);
    for index in 0..60 {
        cx.simulate_input(&format!("person.{index}@example.com,"));
    }
    cx.run_until_parked();
    let (offset, furthest) = field.read_with(cx, |field, _| {
        (field.scroll.offset().y, field.scroll.max_offset().y)
    });
    assert!(furthest > px(0.));
    assert_eq!(offset, -furthest);
}

#[gpui::test]
async fn arrows_and_enter_pick_a_suggestion(cx: &mut TestAppContext) {
    let people = ["Bo Chen <bo@example.com>", "Bob <bob@example.com>"];
    let (field, cx) = field_with_contacts(&people, cx).await;
    cx.simulate_input("bo");
    searched(&field, cx).await;
    assert_eq!(suggested(&field, cx), ["bob@example.com", "bo@example.com"]);
    cx.simulate_keystrokes("down down enter");
    assert_eq!(chips(&field, cx), ["Bo Chen <bo@example.com>"]);
    assert_eq!(text(&field, cx), "");
    assert!(suggested(&field, cx).is_empty());
}

#[gpui::test]
async fn enter_before_the_search_ends_waits_for_it(cx: &mut TestAppContext) {
    let (field, cx) = field_with_contacts(&["Bob <bob@example.com>"], cx).await;
    cx.simulate_input("bo");
    cx.simulate_keystrokes("tab");
    cx.condition(&field, |field, _| !field.chips.is_empty())
        .await;
    assert_eq!(chips(&field, cx), ["Bob <bob@example.com>"]);
}

#[gpui::test]
async fn a_whole_typed_address_wins_over_a_longer_suggestion(cx: &mut TestAppContext) {
    let (field, cx) = field_with_contacts(&["bo@example.com.au"], cx).await;
    cx.simulate_input("bo@example.com");
    searched(&field, cx).await;
    assert_eq!(suggested(&field, cx), ["bo@example.com.au"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(chips(&field, cx), ["bo@example.com"]);
}

#[gpui::test]
async fn escape_closes_the_list_and_a_click_picks_from_it(cx: &mut TestAppContext) {
    let (field, cx) = field_with_contacts(&["Bob <bob@example.com>"], cx).await;
    cx.simulate_input("b");
    searched(&field, cx).await;
    cx.simulate_keystrokes("escape");
    assert!(suggested(&field, cx).is_empty());
    assert_eq!(text(&field, cx), "b");
    cx.simulate_input("o");
    searched(&field, cx).await;
    click(cx, "to-suggestion-0");
    assert_eq!(chips(&field, cx), ["Bob <bob@example.com>"]);
}

#[gpui::test]
async fn an_address_already_added_is_not_suggested(cx: &mut TestAppContext) {
    let people = ["Bo Chen <bo@example.com>", "Bob <bob@example.com>"];
    let (field, cx) = field_with_contacts(&people, cx).await;
    field.update(cx, |field, _| {
        field.set_taken(vec!["bob@example.com".to_owned()]);
    });
    cx.simulate_input("bo");
    searched(&field, cx).await;
    assert_eq!(suggested(&field, cx), ["bo@example.com"]);
}
