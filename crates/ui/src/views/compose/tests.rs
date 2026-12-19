//! Tests that drive a real compose window, with a fake provider behind it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use gpui::{TestAppContext, VisualContext, VisualTestContext};
use paperplane_core::test_support::{FakeMailProvider, MailCall};
use paperplane_core::{Core, MessageBody, NewMessage, ReplyHeaders, RichDoc};

use super::*;
use crate::store::Loadable;
use crate::test_support::{
    click, core_with_mail, finish_animations, inbox_message, memory_core, start, wait_for_threads,
};
use crate::views::SettingsView;
use crate::views::components::Format;

fn open(cx: &mut TestAppContext) -> (Entity<ComposeView>, &mut VisualTestContext) {
    start(cx, memory_core());
    open_window(cx)
}

fn open_window(cx: &mut TestAppContext) -> (Entity<ComposeView>, &mut VisualTestContext) {
    cx.update(ComposeView::open);
    newest_window(cx)
}

fn newest_window(cx: &mut TestAppContext) -> (Entity<ComposeView>, &mut VisualTestContext) {
    cx.run_until_parked();
    let window = cx
        .update(|cx| cx.windows().last().copied())
        .and_then(|window| window.downcast::<ComposeView>())
        .unwrap();
    let view = window.root(cx).unwrap();
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (view, cx)
}

fn emails(field: &Entity<RecipientInput>, cx: &mut VisualTestContext) -> Vec<String> {
    field.read_with(cx, |field, _| {
        field.chips().iter().map(|a| a.email.clone()).collect()
    })
}

#[gpui::test]
async fn typing_starts_in_the_to_field(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    cx.simulate_input("ana@example.com,");
    let to = view.read_with(cx, |view, _| view.to.clone());
    assert_eq!(emails(&to, cx), ["ana@example.com"]);
}

#[gpui::test]
async fn shortcuts_and_buttons_open_cc_and_bcc(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    assert!(cx.debug_bounds("show-cc").is_some());
    cx.simulate_keystrokes("cmd-shift-c");
    finish_animations(cx);
    cx.simulate_input("bo@example.com;");
    click(cx, "show-bcc");
    finish_animations(cx);
    cx.simulate_input("cy@example.com;");
    let [_, cc, bcc] = view.read_with(cx, |view, _| view.recipient_fields());
    assert_eq!(emails(&cc, cx), ["bo@example.com"]);
    assert_eq!(emails(&bcc, cx), ["cy@example.com"]);
    assert!(cx.debug_bounds("show-cc").is_none());
    assert!(cx.debug_bounds("show-bcc").is_none());
}

#[gpui::test]
async fn an_address_stays_only_in_the_first_field_that_has_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    cx.simulate_input("ana@example.com, bo@example.com, ANA@example.com,");
    cx.simulate_keystrokes("cmd-shift-c");
    cx.simulate_input("Bo@example.com, cy@example.com,");
    finish_animations(cx);
    click(cx, "show-bcc");
    cx.simulate_input("ana@example.com, cy@example.com, dee@example.com,");
    let [to, cc, bcc] = view.read_with(cx, |view, _| view.recipient_fields());
    assert_eq!(emails(&to, cx), ["ana@example.com", "bo@example.com"]);
    assert_eq!(emails(&cc, cx), ["cy@example.com"]);
    assert_eq!(emails(&bcc, cx), ["dee@example.com"]);
}

#[gpui::test]
async fn from_shows_with_two_accounts_and_picks_the_sender(cx: &mut TestAppContext) {
    let (core, _provider) = core_with_mail(
        &["ada@example.com", "work@example.com"],
        vec![inbox_message("m1", "t1", "Hi")],
    );
    let store = start(cx, core);
    wait_for_threads(cx, &store, 1).await;
    let (view, cx) = open_window(cx);
    let account = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.account);
    assert_eq!(account(cx), Some(AccountId::new(1)));
    click(cx, "from");
    click(cx, "from-2");
    assert_eq!(account(cx), Some(AccountId::new(2)));
    cx.simulate_input("bo@example.com,");
    let to = view.read_with(cx, |view, _| view.to.clone());
    assert_eq!(emails(&to, cx), ["bo@example.com"], "To kept the focus");
    assert!(cx.debug_bounds("from-menu").is_none());

    // Signing the sender out falls back to the account that is left.
    store.update(cx, |store, cx| store.sign_out(AccountId::new(2), cx));
    cx.condition(&view, |view, _| view.account == Some(AccountId::new(1)))
        .await;
    cx.run_until_parked();
    assert!(cx.debug_bounds("from").is_none());
}

fn add_signature(core: &Core, account: i64, name: &str, body: &str) {
    let body = RichDoc::from_plain_text(body);
    let account = AccountId::new(account);
    block_on(core.compose().add_signature(account, name.to_owned(), body)).unwrap();
}

/// Opens a message from ada@, who has the signatures Work and Short, while work@ has
/// Office. The first of each is the default.
async fn open_with_signatures(
    cx: &mut TestAppContext,
) -> (Entity<ComposeView>, &mut VisualTestContext) {
    let (core, _provider) = core_with_mail(
        &["ada@example.com", "work@example.com"],
        vec![inbox_message("m1", "t1", "Hi")],
    );
    add_signature(&core, 1, "Work", "Ada Lovelace\nAnalyst");
    add_signature(&core, 1, "Short", "A.");
    add_signature(&core, 2, "Office", "The Office");
    let store = start(cx, core);
    wait_for_threads(cx, &store, 1).await;
    cx.condition(&store, |store, _| store.signatures().is_some())
        .await;
    open_window(cx)
}

fn body_text(view: &Entity<ComposeView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.body.read(cx).doc().plain_text())
}

fn shown(view: &Entity<ComposeView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |view, cx| {
        Some(view.shown_signature(cx)?.name.to_string())
    })
}

fn write(view: &Entity<ComposeView>, text: &str, cx: &mut VisualTestContext) {
    let body = view.read_with(cx, |view, _| view.body.clone());
    cx.update(|window, cx| window.focus(&body.focus_handle(cx), cx));
    cx.run_until_parked();
    cx.simulate_input(text);
}

#[gpui::test]
async fn the_default_signature_is_there_and_follows_the_sender(cx: &mut TestAppContext) {
    let (view, cx) = open_with_signatures(cx).await;
    assert_eq!(body_text(&view, cx), "\nAda Lovelace\nAnalyst");
    write(&view, "Hello", cx);
    click(cx, "from");
    click(cx, "from-2");
    assert_eq!(body_text(&view, cx), "Hello\nThe Office");
    assert_eq!(shown(&view, cx).as_deref(), Some("Office"));
}

#[gpui::test]
async fn the_menu_switches_the_signature_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let (view, cx) = open_with_signatures(cx).await;
    write(&view, "Hello", cx);
    click(cx, "signature");
    click(cx, "signature-2");
    assert_eq!(body_text(&view, cx), "Hello\nA.");
    click(cx, "signature");
    click(cx, "signature-0");
    assert_eq!(body_text(&view, cx), "Hello");
    assert_eq!(shown(&view, cx), None);

    // The menu gave the focus back to the body.
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(body_text(&view, cx), "Hello\nA.");
    assert_eq!(shown(&view, cx).as_deref(), Some("Short"));
}

async fn expect_signature_stays(cx: &mut TestAppContext, edit: &str, expected: &str) {
    let (view, cx) = open_with_signatures(cx).await;
    write(&view, "Hello", cx);
    cx.simulate_keystrokes(edit);
    assert_eq!(body_text(&view, cx), expected);
    click(cx, "from");
    click(cx, "from-2");
    assert_eq!(body_text(&view, cx), expected);
}

#[gpui::test]
async fn an_edited_signature_stays_when_the_sender_changes(cx: &mut TestAppContext) {
    expect_signature_stays(cx, "cmd-down backspace", "Hello\nAda Lovelace\nAnalys").await;
}

#[gpui::test]
async fn a_signature_deleted_by_hand_does_not_come_back(cx: &mut TestAppContext) {
    expect_signature_stays(cx, "cmd-shift-down backspace", "Hello").await;
}

#[gpui::test]
async fn signatures_can_be_edited_from_the_menu(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx);
    click(cx, "signature");
    click(cx, "edit-signatures");
    let opened = cx.update(|_, cx| cx.windows().last().copied());
    assert!(opened.and_then(|w| w.downcast::<SettingsView>()).is_some());
}

#[gpui::test]
async fn the_window_title_follows_the_subject(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let subject = view.read_with(cx, |view, _| view.subject.clone());
    cx.update(|window, cx| window.focus(&subject.focus_handle(cx), cx));
    cx.run_until_parked();
    cx.simulate_input("Launch notes");
    assert_eq!(cx.window_title().as_deref(), Some("Launch notes"));
    cx.simulate_keystrokes("cmd-a backspace");
    assert_eq!(cx.window_title().as_deref(), Some(UNTITLED));
}

#[gpui::test]
async fn the_body_takes_formatted_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let body = view.read_with(cx, |view, _| view.body.clone());
    cx.update(|window, cx| window.focus(&body.focus_handle(cx), cx));
    cx.run_until_parked();
    cx.simulate_input("## Agenda");
    let doc = body.read_with(cx, |body, _| body.doc().clone());
    assert_eq!(doc.plain_text(), "Agenda");
    assert_eq!(doc.blocks[0].kind, paperplane_core::BlockKind::Heading2);
}

/// A thread with one message from Bob to ada@, cy@ and, in Cc, dee@.
fn answerable() -> NewMessage {
    NewMessage {
        to_addrs: "ada@example.com, Cy <cy@example.com>".to_owned(),
        reply_headers: ReplyHeaders {
            cc_addrs: "dee@example.com".to_owned(),
            message_id: "<one@example.com>".to_owned(),
            ..ReplyHeaders::default()
        },
        ..inbox_message("m1", "t1", "Lunch")
    }
}

async fn open_answer(
    cx: &mut TestAppContext,
    kind: ReplyKind,
) -> (
    Entity<ComposeView>,
    Arc<FakeMailProvider>,
    &mut VisualTestContext,
) {
    let (core, provider) =
        core_with_mail(&["ada@example.com", "work@example.com"], vec![answerable()]);
    let body = MessageBody {
        text: "Noon?".to_owned(),
        ..MessageBody::default()
    };
    provider.set_body("m1", body);
    add_signature(&core, 1, "Work", "Ada Lovelace");
    add_signature(&core, 1, "Short", "A.");
    let short = SignatureId::new(2);
    let ada = AccountId::new(1);
    let compose = core.compose();
    block_on(compose.set_default_signature(ada, MessageKind::Reply, Some(short))).unwrap();
    let store = start(cx, core);
    wait_for_threads(cx, &store, 1).await;
    cx.condition(&store, |store, _| store.signatures().is_some())
        .await;
    // Both accounts have the thread, and the list shows ada@'s.
    let thread = store.read_with(cx, |store, _| match store.threads_state() {
        Loadable::Ready(threads) => threads[0].id,
        _ => unreachable!("the threads are loaded"),
    });
    let opening = cx.update(|cx| ComposeView::open_reply(thread, None, kind, cx));
    opening.await.unwrap();
    let (view, cx) = newest_window(cx);
    (view, provider, cx)
}

#[gpui::test]
async fn a_reply_is_filled_in_and_typing_starts_above_the_signature(cx: &mut TestAppContext) {
    let (view, provider, cx) = open_answer(cx, ReplyKind::ReplyAll).await;
    assert_eq!(cx.window_title().as_deref(), Some("Re: Lunch"));
    let [to, cc, _] = view.read_with(cx, |view, _| view.recipient_fields());
    assert_eq!(emails(&to, cx), ["bob@example.com", "cy@example.com"]);
    assert_eq!(emails(&cc, cx), ["dee@example.com"]);
    assert!(cx.debug_bounds("show-cc").is_none(), "the Cc row is open");

    cx.simulate_input("Yes");
    let text = body_text(&view, cx);
    assert!(text.starts_with("Yes\nA.\n\nOn "), "{text}");
    assert!(text.ends_with(", Bob wrote:\nNoon?"), "{text}");
    cx.simulate_keystrokes("cmd-z");
    assert!(body_text(&view, cx).starts_with("\nA.\n"));

    // A signature picked after having none goes above the quote too.
    click(cx, "signature");
    click(cx, "signature-0");
    click(cx, "signature");
    click(cx, "signature-1");
    assert!(body_text(&view, cx).starts_with("\nAda Lovelace\n\nOn "));

    provider.take_calls();
    cx.simulate_keystrokes("cmd-enter");
    wait_until_closed(cx).await;
    let calls = provider.take_calls();
    let Some(MailCall::Send(raw, thread)) = calls.iter().find(|c| matches!(c, MailCall::Send(..)))
    else {
        panic!("nothing was sent: {calls:?}");
    };
    let raw = String::from_utf8_lossy(raw);
    assert!(raw.contains("In-Reply-To: <one@example.com>"), "{raw}");
    assert!(raw.contains("References: <one@example.com>"), "{raw}");
    assert_eq!(thread.as_deref(), Some("t1"));
}

#[gpui::test]
async fn a_forward_asks_who_it_goes_to(cx: &mut TestAppContext) {
    let (view, _provider, cx) = open_answer(cx, ReplyKind::Forward).await;
    assert_eq!(cx.window_title().as_deref(), Some("Fwd: Lunch"));
    assert!(!view.read_with(cx, |view, cx| view.can_send(cx)));
    cx.simulate_input("eve@example.com,");
    let to = view.read_with(cx, |view, _| view.to.clone());
    assert_eq!(emails(&to, cx), ["eve@example.com"]);
    let draft = view.read_with(cx, |view, cx| view.headers(cx));
    assert_eq!(draft.reply.unwrap().thread_remote_id, None);
    assert!(body_text(&view, cx).starts_with("\nA.\n\n---------- Forwarded message"));
}

#[gpui::test]
async fn a_reply_from_another_account_leaves_the_thread(cx: &mut TestAppContext) {
    let (view, _provider, cx) = open_answer(cx, ReplyKind::Reply).await;
    let thread = |cx: &mut VisualTestContext| {
        let draft = view.read_with(cx, |view, cx| view.headers(cx));
        draft.reply.unwrap().thread_remote_id
    };
    assert_eq!(thread(cx).as_deref(), Some("t1"));
    click(cx, "from");
    click(cx, "from-2");
    assert_eq!(thread(cx), None);
}

fn network_error() -> CoreError {
    CoreError::Network("offline".to_owned())
}

/// Opens a message from ada@ and fills in `to` and `subject`.
async fn open_filled<'a>(
    cx: &'a mut TestAppContext,
    to: &str,
    subject: &str,
) -> (
    Entity<ComposeView>,
    Arc<FakeMailProvider>,
    Core,
    &'a mut VisualTestContext,
) {
    let messages = vec![inbox_message("m1", "t1", "Hi")];
    let (core, provider) = core_with_mail(&["ada@example.com"], messages);
    let store = start(cx, core.clone());
    wait_for_threads(cx, &store, 1).await;
    let (view, cx) = open_window(cx);
    cx.simulate_input(to);
    let field = view.read_with(cx, |view, _| view.subject.clone());
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_text(subject.to_owned(), window, cx)
        });
    });
    cx.run_until_parked();
    (view, provider, core, cx)
}

fn sent(provider: &FakeMailProvider) -> Vec<String> {
    let calls = provider.take_calls().into_iter();
    calls
        .filter_map(|call| match call {
            MailCall::Send(raw, _) => Some(String::from_utf8(raw).unwrap()),
            _ => None,
        })
        .collect()
}

fn is_open(cx: &mut VisualTestContext) -> bool {
    let window = cx.window_handle();
    let windows = cx.cx.update(|cx| cx.windows());
    windows.contains(&window)
}

/// Runs the app until `done`, for what neither an event nor a redraw announces.
fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.background_executor.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "it never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

async fn wait_until_closed(cx: &mut VisualTestContext) {
    wait_for(cx, |cx| !is_open(cx));
}

fn drafts(core: &Core) -> usize {
    block_on(core.compose().drafts(AccountId::new(1)))
        .unwrap()
        .len()
}

#[gpui::test]
async fn cmd_enter_sends_once_and_closes_the_window(cx: &mut TestAppContext) {
    // The address has no comma after it, so it is not a chip yet.
    let (view, provider, core, cx) = open_filled(cx, "bo@example.com", "Lunch").await;
    write(&view, "Noon?", cx);
    cx.simulate_keystrokes("cmd-enter");
    wait_until_closed(cx).await;
    let sent = sent(&provider);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("To: <bo@example.com>"), "{}", sent[0]);
    assert!(sent[0].contains("Subject: Lunch"));
    assert!(sent[0].contains("Noon?"));
    assert_eq!(drafts(&core), 0);
}

#[gpui::test]
async fn a_failed_send_keeps_the_message_and_retry_sends_it(cx: &mut TestAppContext) {
    let (view, provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    write(&view, "Noon?", cx);
    provider.expect_send(Err(network_error()));
    click(cx, "send");
    cx.condition(&view, |view, _| {
        matches!(view.activity, Activity::Failed(..))
    })
    .await;
    cx.simulate_resize(size(px(480.), px(360.)));
    cx.run_until_parked();
    let error = cx.debug_bounds("send-error").unwrap();
    let retry = cx.debug_bounds("retry").unwrap();
    assert!(retry.right() <= error.right() && error.right() <= px(480.));
    assert_eq!(drafts(&core), 1);
    cx.simulate_input(" Or one.");
    assert_eq!(body_text(&view, cx), "Noon? Or one.", "the focus is back");
    assert_eq!(sent(&provider).len(), 1);

    click(cx, "retry");
    wait_until_closed(cx).await;
    let sent = sent(&provider);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("Noon? Or one."));
    assert_eq!(drafts(&core), 0, "the retry used the same draft");
}

#[gpui::test]
async fn the_window_is_locked_while_sending(cx: &mut TestAppContext) {
    let (view, _provider, _core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    write(&view, "Noon?", cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.lock(Finish::Send, Task::ready(()), window, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_input("x");
    cx.simulate_keystrokes("cmd-shift-c");
    click(cx, "body");
    cx.simulate_input("x");
    assert_eq!(body_text(&view, cx), "Noon?");
    assert!(!view.read_with(cx, |view, _| view.shows_cc));
    assert!(!cx.simulate_close());

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.finished(Err(network_error()), window, cx);
        });
    });
    assert!(!cx.simulate_close());
    assert!(cx.cx.has_pending_prompt(), "it can be closed again");
}

#[gpui::test]
async fn send_needs_valid_recipients(cx: &mut TestAppContext) {
    let (view, provider, _core, cx) = open_filled(cx, "", "Lunch").await;
    let can_send = |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.can_send(cx));
    assert!(!can_send(cx));
    cx.simulate_input("bo");
    assert!(!can_send(cx));
    click(cx, "send");
    cx.simulate_keystrokes("cmd-enter");
    let to = view.read_with(cx, |view, _| view.to.clone());
    assert_eq!(emails(&to, cx), ["bo"], "what is wrong shows as a chip");
    assert!(!view.read_with(cx, |view, _| view.is_busy()));

    cx.simulate_keystrokes("backspace backspace");
    cx.simulate_input("bo@example.com");
    assert!(can_send(cx), "typed addresses count");
    assert!(sent(&provider).is_empty());
}

#[gpui::test]
async fn a_missing_subject_is_asked_about_first(cx: &mut TestAppContext) {
    let (view, provider, _core, cx) = open_filled(cx, "bo@example.com,", "").await;
    click(cx, "send");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.is_busy()));
    cx.simulate_input("Lunch");
    let subject = view.read_with(cx, |view, cx| view.subject.read(cx).text().to_owned());
    assert_eq!(subject, "Lunch", "the subject has the focus");

    cx.simulate_keystrokes("cmd-a backspace cmd-enter");
    assert!(sent(&provider).is_empty());
    cx.simulate_prompt_answer("Send");
    wait_until_closed(cx).await;
    assert_eq!(sent(&provider).len(), 1);
}

/// The texts of ada@'s drafts, the latest first.
fn draft_texts(core: &Core) -> Vec<String> {
    let drafts = block_on(core.compose().drafts(AccountId::new(1))).unwrap();
    let text = |saved: &SavedDraft| saved.draft.body.plain_text();
    drafts.iter().map(text).collect()
}

/// Lets the writing pause, and waits for the save that follows.
fn pause_writing(view: &Entity<ComposeView>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(2));
    wait_for(cx, |cx| {
        view.read_with(cx, |view, cx| {
            view.saving.is_none() && view.saved.as_ref() == Some(&view.message(cx))
        })
    });
}

#[gpui::test]
async fn a_pause_in_the_writing_saves_one_draft(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    write(&view, "Noon?", cx);
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(1500));
    cx.simulate_input(" Or one?");
    cx.executor().advance_clock(Duration::from_millis(1500));
    cx.run_until_parked();
    assert_eq!(drafts(&core), 0, "the writing went on");
    pause_writing(&view, cx);
    assert_eq!(draft_texts(&core), ["Noon? Or one?"]);
    cx.simulate_input(" Or two?");
    pause_writing(&view, cx);
    assert_eq!(draft_texts(&core), ["Noon? Or one? Or two?"]);
}

#[gpui::test]
async fn a_change_during_a_save_is_saved_next(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    write(&view, "Noon?", cx);
    // The first save gives the draft its id. A second one without it would make another.
    cx.cx.update(ComposeView::save_all);
    cx.simulate_input(" Or one?");
    cx.cx.update(ComposeView::save_all);
    wait_for(cx, |cx| view.read_with(cx, |view, _| view.draft.is_some()));
    pause_writing(&view, cx);
    assert_eq!(draft_texts(&core), ["Noon? Or one?"]);
}

#[gpui::test]
async fn an_untouched_window_closes_at_once(cx: &mut TestAppContext) {
    let (view, cx) = open_with_signatures(cx).await;
    click(cx, "signature");
    click(cx, "signature-2");
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.saving.is_none() && view.draft.is_none()));
    cx.simulate_keystrokes("cmd-w");
    assert!(!cx.cx.has_pending_prompt());
    wait_until_closed(cx).await;
}

#[gpui::test]
async fn an_untouched_reply_closes_at_once(cx: &mut TestAppContext) {
    let (view, _provider, cx) = open_answer(cx, ReplyKind::ReplyAll).await;
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.saving.is_none() && view.draft.is_none()));
    assert!(cx.simulate_close());
}

#[gpui::test]
async fn closing_a_written_message_asks_what_to_do_with_it(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    write(&view, "Noon?", cx);
    assert!(!cx.simulate_close(), "the close button asks too");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(is_open(cx));
    cx.simulate_input("!");
    assert_eq!(body_text(&view, cx), "Noon?!");

    cx.simulate_keystrokes("cmd-w");
    cx.simulate_prompt_answer("Save Draft");
    wait_until_closed(cx).await;
    assert_eq!(draft_texts(&core), ["Noon?!"]);
}

#[gpui::test]
async fn discarding_deletes_what_was_saved(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    write(&view, "Noon?", cx);
    pause_writing(&view, cx);
    assert_eq!(drafts(&core), 1);
    cx.simulate_keystrokes("cmd-w");
    cx.simulate_prompt_answer("Discard");
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 0);
}

#[gpui::test]
async fn an_emptied_message_leaves_no_draft(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_filled(cx, "", "").await;
    write(&view, "Noon?", cx);
    pause_writing(&view, cx);
    assert_eq!(drafts(&core), 1);
    cx.simulate_keystrokes("cmd-a backspace cmd-w");
    assert!(!cx.cx.has_pending_prompt());
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 0);
}

/// Saves a draft with the signature Short, and opens it.
async fn open_saved(
    cx: &mut TestAppContext,
) -> (Entity<ComposeView>, DraftId, Core, &mut VisualTestContext) {
    let messages = vec![inbox_message("m1", "t1", "Hi")];
    let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
    add_signature(&core, 1, "Work", "Ada Lovelace");
    add_signature(&core, 1, "Short", "A.");
    let mut body = RichDoc::from_plain_text("Noon?");
    body.set_signature(Some(&RichDoc::from_plain_text("A.")));
    let draft = Draft {
        to: Address::parse_list("Bo <bo@example.com>"),
        bcc: Address::parse_list("cy@example.com"),
        subject: "Lunch".to_owned(),
        body,
        signature: Some(SignatureId::new(2)),
        ..Draft::new(AccountId::new(1))
    };
    let id = block_on(core.compose().save_draft(None, draft)).unwrap();
    let store = start(cx, core.clone());
    wait_for_threads(cx, &store, 1).await;
    cx.condition(&store, |store, _| store.signatures().is_some())
        .await;
    for _ in 0..2 {
        let opening = cx.update(|cx| ComposeView::open_draft(id, cx));
        opening.await.unwrap();
        cx.run_until_parked();
    }
    assert_eq!(cx.windows().len(), 1, "a draft has one window");
    let (view, cx) = newest_window(cx);
    (view, id, core, cx)
}

#[gpui::test]
async fn a_saved_draft_opens_as_it_was_left(cx: &mut TestAppContext) {
    let (view, _id, core, cx) = open_saved(cx).await;
    assert_eq!(cx.window_title().as_deref(), Some("Lunch"));
    let [to, _, bcc] = view.read_with(cx, |view, _| view.recipient_fields());
    assert_eq!(emails(&to, cx), ["bo@example.com"]);
    assert_eq!(emails(&bcc, cx), ["cy@example.com"]);
    assert_eq!(body_text(&view, cx), "Noon?\nA.");
    assert_eq!(shown(&view, cx).as_deref(), Some("Short"));
    assert!(cx.simulate_close(), "nothing changed, so nothing is asked");
    assert_eq!(drafts(&core), 1);
}

#[gpui::test]
async fn a_reopened_draft_is_saved_in_its_place(cx: &mut TestAppContext) {
    let (view, id, core, cx) = open_saved(cx).await;
    cx.simulate_input("Or one? ");
    // Choosing a signature is not writing, but it is kept.
    click(cx, "signature");
    click(cx, "signature-1");
    cx.simulate_keystrokes("cmd-w");
    cx.simulate_prompt_answer("Save Draft");
    wait_until_closed(cx).await;
    drop(view);
    let saved = block_on(core.compose().draft(id)).unwrap().unwrap().draft;
    assert_eq!(saved.body.plain_text(), "Or one? Noon?\nAda Lovelace");
    assert_eq!(saved.signature, Some(SignatureId::new(1)));
    assert_eq!(drafts(&core), 1);
}

#[gpui::test]
async fn deleting_a_draft_closes_its_window(cx: &mut TestAppContext) {
    let (_view, id, core, cx) = open_saved(cx).await;
    cx.update(|_, cx| cx.defer(move |cx| ComposeView::delete_draft(id, cx)));
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 0);
}

#[gpui::test]
async fn a_deleted_signature_does_not_keep_a_draft_from_being_saved(cx: &mut TestAppContext) {
    let (view, id, core, cx) = open_saved(cx).await;
    block_on(core.compose().delete_signature(SignatureId::new(2))).unwrap();
    wait_for(cx, |cx| {
        view.read_with(cx, |view, cx| view.message(cx).signature.is_none())
    });
    cx.simulate_input("x");
    pause_writing(&view, cx);
    let saved = block_on(core.compose().draft(id)).unwrap().unwrap().draft;
    assert_eq!(saved.body.plain_text(), "xNoon?\nA.");
    assert_eq!(saved.signature, None);
}

#[gpui::test]
async fn tab_goes_round_the_fields_that_are_shown(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let focused = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let view = view.read(cx);
            let fields = [
                ("to", view.to.focus_handle(cx)),
                ("cc", view.cc.focus_handle(cx)),
                ("bcc", view.bcc.focus_handle(cx)),
                ("subject", view.subject.focus_handle(cx)),
                ("body", view.body.focus_handle(cx)),
            ];
            let focused = fields.iter().find(|(_, field)| field.is_focused(window));
            focused.map(|(name, _)| *name)
        })
    };
    let mut seen = vec![];
    for _ in 0..4 {
        seen.extend(focused(cx));
        cx.simulate_keystrokes("tab");
    }
    assert_eq!(seen, ["to", "subject", "body", "to"]);
    cx.simulate_keystrokes("cmd-shift-c tab");
    assert_eq!(focused(cx), Some("subject"));
    cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
    assert_eq!(focused(cx), Some("body"));

    // In a list Tab indents, and an address that is typed becomes a chip first.
    cx.simulate_input("- one");
    cx.simulate_keystrokes("tab");
    assert_eq!(focused(cx), Some("body"));
    cx.simulate_keystrokes("shift-tab cmd-shift-8 tab");
    cx.simulate_input("bo@example.com");
    cx.simulate_keystrokes("tab");
    assert_eq!(focused(cx), Some("to"));
    let to = view.read_with(cx, |view, _| view.to.clone());
    assert_eq!(emails(&to, cx), ["bo@example.com"]);
}

#[gpui::test]
async fn the_format_bar_formats_the_body_and_fits_the_smallest_window(cx: &mut TestAppContext) {
    let (view, cx) = open_with_signatures(cx).await;
    let body = view.read_with(cx, |view, _| view.body.clone());
    // A button also moves the focus to the body.
    click(cx, "format-bold");
    cx.simulate_input("Hi");
    click(cx, "format-h1");
    click(cx, "format-bullets");
    body.read_with(cx, |body, _| {
        let first = &body.doc().blocks[0];
        assert_eq!(first.text(), "Hi");
        assert_eq!(first.runs[0].marks, paperplane_core::Marks::BOLD);
        assert!(body.has_format(Format::Mark(paperplane_core::Marks::BOLD)));
        let list =
            |ordered| Format::Kind(paperplane_core::BlockKind::ListItem { ordered, depth: 0 });
        assert!(body.has_format(list(false)) && !body.has_format(list(true)));
    });

    cx.simulate_resize(size(px(480.), px(360.)));
    cx.run_until_parked();
    let bar = cx.debug_bounds("format-bar").unwrap();
    let (link, signature) = (
        cx.debug_bounds("format-link").unwrap(),
        cx.debug_bounds("signature").unwrap(),
    );
    assert!(link.right() <= signature.left());
    assert!(signature.right() <= bar.right() && bar.right() <= px(480.));
}
