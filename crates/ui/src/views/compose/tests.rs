//! Tests that drive a real compose window, with a fake provider behind it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use gpui::{
    ExternalPaths, FileDropEvent, OperatingSystem, TestAppContext, VisualContext, VisualTestContext,
};
use paperplane_core::test_support::{FakeMailProvider, FakeUpdater, MailCall};
use paperplane_core::{
    Attachment, CarriedFiles, Core, MessageAttachment, MessageBody, NewMessage, ReplyHeaders,
    RichDoc, UpdateState, UpdateSupport,
};

use super::*;
use crate::store::Loadable;
use crate::test_support::{
    builder_with_mail, click, core_with_mail, finish_animations, inbox_message, memory_core,
    run_on, start, wait_for_threads,
};
use crate::views::components::Format;
use crate::views::{RootView, SettingsView};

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
    cx.simulate_keystrokes("secondary-shift-c");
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
    cx.simulate_keystrokes("secondary-shift-c");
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
    cx.simulate_keystrokes("secondary-z");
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
    run_on(OperatingSystem::Mac, cx);
    expect_signature_stays(cx, "cmd-down backspace", "Hello\nAda Lovelace\nAnalys").await;
}

#[gpui::test]
async fn a_signature_deleted_by_hand_does_not_come_back(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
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
    cx.simulate_keystrokes("secondary-a backspace");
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
    cx.simulate_keystrokes("secondary-z");
    assert!(body_text(&view, cx).starts_with("\nA.\n"));

    // A signature picked after having none goes above the quote too.
    click(cx, "signature");
    click(cx, "signature-0");
    click(cx, "signature");
    click(cx, "signature-1");
    assert!(body_text(&view, cx).starts_with("\nAda Lovelace\n\nOn "));

    provider.take_calls();
    cx.simulate_keystrokes("secondary-enter");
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
    wait_for(cx, |cx| {
        // A sent message's window stays until its send-off covers it. No frame of that is
        // drawn here, so it closes when it has waited long enough.
        cx.executor().advance_clock(Duration::from_millis(300));
        !is_open(cx)
    });
}

fn drafts(core: &Core) -> usize {
    block_on(core.compose().drafts(AccountId::new(1)))
        .unwrap()
        .len()
}

#[gpui::test]
async fn cmd_enter_sends_once_and_closes_the_window(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Mac, cx);
    expect_sent_once("cmd-enter", cx).await;
}

#[gpui::test]
async fn on_windows_ctrl_enter_sends(cx: &mut TestAppContext) {
    run_on(OperatingSystem::Windows, cx);
    expect_sent_once("ctrl-enter", cx).await;
}

async fn expect_sent_once(keys: &str, cx: &mut TestAppContext) {
    // The address has no comma after it, so it is not a chip yet.
    let (view, provider, core, cx) = open_filled(cx, "bo@example.com", "Lunch").await;
    write(&view, "Noon?", cx);
    cx.simulate_keystrokes(keys);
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
    cx.simulate_keystrokes("secondary-shift-c");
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
async fn restarting_into_an_update_waits_while_sending(cx: &mut TestAppContext) {
    let updater = Arc::new(FakeUpdater::new(UpdateSupport::Installs));
    updater.expect_check(Ok(Some(FakeUpdater::release("0.1.90"))));
    let messages = vec![inbox_message("m1", "t1", "Hi")];
    let (core, _provider) = builder_with_mail(&["ada@example.com"], messages);
    let store = start(cx, core.updater(updater).build().unwrap());
    let main = cx.add_window(RootView::new);
    wait_for_threads(cx, &store, 1).await;
    let mut main = VisualTestContext::from_window(main.into(), cx);
    main.run_until_parked();
    assert!(main.debug_bounds("restart-to-update").is_none());
    store.read_with(cx, |store, _| store.check_for_updates());
    cx.condition(&store, |store, _| {
        matches!(store.update_state(), UpdateState::Ready(_))
    })
    .await;

    let mut restarted = cx.expect_restart();
    let (view, compose) = open_window(cx);
    compose.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.lock(Finish::Send, Task::ready(()), window, cx);
        });
    });
    click(&mut main, "restart-to-update");
    main.update(|_, cx| crate::updates::restart(cx));
    assert_eq!(restarted.try_recv(), Ok(None));

    compose.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.finished(Err(network_error()), window, cx);
        });
    });
    click(&mut main, "restart-to-update");
    assert!(restarted.try_recv().unwrap().is_some());
}

#[gpui::test]
async fn send_needs_valid_recipients(cx: &mut TestAppContext) {
    let (view, provider, _core, cx) = open_filled(cx, "", "Lunch").await;
    let can_send = |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.can_send(cx));
    assert!(!can_send(cx));
    cx.simulate_input("bo");
    assert!(!can_send(cx));
    click(cx, "send");
    cx.simulate_keystrokes("secondary-enter");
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

    cx.simulate_keystrokes("secondary-a backspace secondary-enter");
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
    cx.simulate_keystrokes("secondary-w");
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

    cx.simulate_keystrokes("secondary-w");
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
    cx.simulate_keystrokes("secondary-w");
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
    cx.simulate_keystrokes("secondary-a backspace secondary-w");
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
    cx.simulate_keystrokes("secondary-w");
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
    cx.simulate_keystrokes("secondary-shift-c tab");
    assert_eq!(focused(cx), Some("subject"));
    cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
    assert_eq!(focused(cx), Some("body"));

    // In a list Tab indents, and an address that is typed becomes a chip first.
    cx.simulate_input("- one");
    cx.simulate_keystrokes("tab");
    assert_eq!(focused(cx), Some("body"));
    cx.simulate_keystrokes("shift-tab secondary-shift-8 tab");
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

/// A folder of files to attach, deleted when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let name = format!("paperplane-compose-{test}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn drop_files(cx: &mut VisualTestContext, paths: &[PathBuf]) {
    cx.run_until_parked();
    let position = cx.debug_bounds("body").unwrap().center();
    let paths: ExternalPaths = ExternalPaths(paths.iter().cloned().collect());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
}

/// Waits until no file is being read or removed.
fn wait_for_files(view: &Entity<ComposeView>, cx: &mut VisualTestContext) {
    wait_for(cx, |cx| {
        view.read_with(cx, |view, _| view.files.work.is_none())
    });
}

fn names<'a>(files: impl IntoIterator<Item = &'a paperplane_core::DraftAttachment>) -> Vec<String> {
    files.into_iter().map(|f| f.file.name.clone()).collect()
}

fn shown_files(view: &Entity<ComposeView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| names(&view.files.added()))
}

/// The names of the files on ada@'s drafts.
fn stored_files(core: &Core) -> Vec<String> {
    let drafts = block_on(core.compose().drafts(AccountId::new(1))).unwrap();
    names(drafts.iter().flat_map(|saved| &saved.draft.attachments))
}

fn notice(view: &Entity<ComposeView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |view, _| {
        view.files.notice.as_ref().map(|n| n.to_string())
    })
}

#[gpui::test]
async fn dropped_files_show_as_chips_and_are_stored_with_the_draft(cx: &mut TestAppContext) {
    let folder = Folder::new("drop");
    let (view, _provider, core, cx) = open_filled(cx, "", "").await;
    assert!(cx.debug_bounds("files").is_none());
    drop_files(
        cx,
        &[folder.file("b.pdf", "two"), folder.file("a.txt", "one")],
    );
    wait_for_files(&view, cx);
    assert_eq!(shown_files(&view, cx), ["b.pdf", "a.txt"]);
    assert_eq!(stored_files(&core), ["b.pdf", "a.txt"]);
    assert_eq!(drafts(&core), 1);
    finish_animations(cx);
    assert!(cx.debug_bounds("file-1").is_some() && cx.debug_bounds("files-total").is_some());

    // More files go to the same draft, and the row is still there after a save.
    drop_files(cx, &[folder.file("c.txt", "three")]);
    wait_for_files(&view, cx);
    write(&view, "Noon?", cx);
    pause_writing(&view, cx);
    assert_eq!(stored_files(&core), ["b.pdf", "a.txt", "c.txt"]);
    assert_eq!(drafts(&core), 1);
}

#[gpui::test]
async fn files_are_picked_with_a_shortcut_and_removed_with_the_mouse_or_keys(
    cx: &mut TestAppContext,
) {
    let folder = Folder::new("pick");
    let (view, _provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    let can_send = |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.can_send(cx));
    cx.simulate_keystrokes("secondary-shift-a");
    assert!(!can_send(cx), "the message may still get a file");
    cx.cx.simulate_path_prompt_response(|options| {
        assert!(options.files && options.multiple && !options.directories);
        None
    });
    cx.run_until_parked();
    assert!(can_send(cx));

    click(cx, "attach");
    let picked = ["a.txt", "b.txt", "c.txt", "d.txt"].map(|name| folder.file(name, name));
    cx.cx
        .simulate_path_prompt_response(|_| Some(picked.to_vec()));
    cx.run_until_parked();
    wait_for_files(&view, cx);
    finish_animations(cx);
    click(cx, "remove-file-1");
    wait_for_files(&view, cx);
    assert_eq!(stored_files(&core), ["a.txt", "c.txt", "d.txt"]);

    // Tab goes from the body to the files.
    write(&view, "Noon?", cx);
    cx.simulate_keystrokes("tab right backspace");
    wait_for_files(&view, cx);
    assert_eq!(stored_files(&core), ["a.txt", "d.txt"]);
    cx.simulate_keystrokes("delete left");
    wait_for_files(&view, cx);
    assert_eq!(
        stored_files(&core),
        ["a.txt"],
        "its neighbour had the focus"
    );
    cx.simulate_keystrokes("backspace");
    wait_for_files(&view, cx);
    assert!(stored_files(&core).is_empty());
    cx.simulate_input("!");
    assert_eq!(body_text(&view, cx), "Noon?!", "the body has the focus");
}

#[gpui::test]
async fn a_message_with_only_a_file_asks_before_closing(cx: &mut TestAppContext) {
    let folder = Folder::new("close");
    let (view, _provider, core, cx) = open_filled(cx, "", "").await;
    drop_files(cx, &[folder.file("a.txt", "one")]);
    assert!(!cx.simulate_close());
    cx.simulate_prompt_answer("Cancel");
    wait_for_files(&view, cx);
    assert!(!cx.simulate_close());
    cx.simulate_prompt_answer("Discard");
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 0);
}

#[gpui::test]
async fn closing_waits_for_files_still_being_read(cx: &mut TestAppContext) {
    let folder = Folder::new("wait");
    let (view, _provider, core, cx) = open_filled(cx, "", "").await;
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.add_files(vec![folder.file("a.txt", "one")], cx);
        });
    });
    assert!(view.read_with(cx, |view, _| view.files.is_reading()));
    assert!(!cx.simulate_close(), "a file being read counts as writing");
    cx.simulate_prompt_answer("Save Draft");
    wait_until_closed(cx).await;
    assert_eq!(stored_files(&core), ["a.txt"]);

    // One that cannot be read keeps the window open, or nobody would notice.
    let (view, cx) = open_window(&mut cx.cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.add_files(vec![folder.0.join("missing.txt")], cx);
            view.finish(Finish::Save, window, cx);
        });
    });
    wait_for(cx, |cx| view.read_with(cx, |view, _| !view.is_busy()));
    assert!(is_open(cx));
    assert!(notice(&view, cx).unwrap().contains("missing.txt"));
    let failed = view.read_with(cx, |view, _| matches!(view.activity, Activity::Failed(..)));
    assert!(!failed, "one bar is enough");
}

#[gpui::test]
async fn send_waits_for_the_files_and_takes_them_along(cx: &mut TestAppContext) {
    let folder = Folder::new("send");
    let (view, provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    let path = folder.file("menu.txt", "soup");
    cx.update(|_, cx| view.update(cx, |view, cx| view.add_files(vec![path], cx)));
    assert!(!view.read_with(cx, |view, cx| view.can_send(cx)));
    wait_for_files(&view, cx);
    click(cx, "send");
    wait_until_closed(cx).await;
    let sent = sent(&provider);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("menu.txt"), "{}", sent[0]);
    assert!(sent[0].contains("\r\nsoup\r\n"), "{}", sent[0]);
    assert_eq!(drafts(&core), 0);
}

#[gpui::test]
async fn a_file_just_removed_is_not_sent(cx: &mut TestAppContext) {
    let folder = Folder::new("unsend");
    let (view, provider, _core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    drop_files(
        cx,
        &[folder.file("a.txt", "one"), folder.file("b.txt", "two")],
    );
    wait_for_files(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.remove_file(0, window, cx);
            view.send(&SendMessage, window, cx);
        });
    });
    wait_until_closed(cx).await;
    let sent = sent(&provider);
    assert!(sent[0].contains("b.txt") && !sent[0].contains("a.txt"));
}

#[gpui::test]
async fn folders_are_skipped_and_a_bar_says_so(cx: &mut TestAppContext) {
    let folder = Folder::new("folders");
    let (view, _provider, core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    let photos = folder.0.join("photos");
    std::fs::create_dir(&photos).unwrap();
    drop_files(cx, &[photos.clone(), folder.file("a.txt", "one")]);
    wait_for_files(&view, cx);
    assert_eq!(stored_files(&core), ["a.txt"]);
    let one = notice(&view, cx).unwrap();
    assert!(one.starts_with("“photos” was not attached."), "{one}");

    drop_files(cx, &[photos.clone(), photos]);
    wait_for_files(&view, cx);
    let two = notice(&view, cx).unwrap();
    assert!(two.starts_with("2 files were not attached."), "{two}");
    click(cx, "dismiss");
    assert!(cx.debug_bounds("file-notice").is_none());
}

#[gpui::test]
async fn a_saved_draft_opens_with_its_files(cx: &mut TestAppContext) {
    let (core, _provider) = core_with_mail(
        &["ada@example.com", "work@example.com"],
        vec![inbox_message("m1", "t1", "Hi")],
    );
    let compose = core.compose();
    let id = block_on(compose.save_draft(None, Draft::new(AccountId::new(1)))).unwrap();
    let file = Attachment {
        name: "a.txt".to_owned(),
        mime_type: "text/plain".to_owned(),
        size: 0,
    };
    block_on(compose.attach_bytes(id, file, b"one".to_vec())).unwrap();
    let store = start(cx, core.clone());
    wait_for_threads(cx, &store, 1).await;
    let opening = cx.update(|cx| ComposeView::open_draft(id, cx));
    opening.await.unwrap();
    let (view, cx) = newest_window(cx);
    assert_eq!(shown_files(&view, cx), ["a.txt"]);

    // The draft is deleted with its account, so the file is gone too.
    store.update(cx, |store, cx| store.sign_out(AccountId::new(1), cx));
    cx.condition(&view, |view, _| view.account == Some(AccountId::new(2)))
        .await;
    assert!(shown_files(&view, cx).is_empty());
    assert!(notice(&view, cx).is_some());
}

#[gpui::test]
async fn the_file_row_fits_the_smallest_window(cx: &mut TestAppContext) {
    let folder = Folder::new("fits");
    let (view, _provider, _core, cx) = open_filled(cx, "", "").await;
    let long = format!("{}.pdf", "a very long name ".repeat(12));
    let mut files = vec![folder.file(&long, "x")];
    files.extend((0..20).map(|n| folder.file(&format!("file-{n}.txt"), "x")));
    cx.simulate_resize(size(px(480.), px(360.)));
    drop_files(cx, &files);
    wait_for_files(&view, cx);
    finish_animations(cx);
    let row = cx.debug_bounds("files").unwrap();
    let total = cx.debug_bounds("files-total").unwrap();
    let first = cx.debug_bounds("file-0").unwrap();
    assert!(row.bottom() <= px(360.) && row.size.height <= px(112.));
    assert!(total.right() <= px(480.) && first.right() <= total.left());
    assert!(cx.debug_bounds("body").unwrap().size.height > px(40.));
}

#[gpui::test]
async fn sending_big_files_names_their_size(cx: &mut TestAppContext) {
    let folder = Folder::new("big");
    let (view, _provider, _core, cx) = open_filled(cx, "bo@example.com,", "Lunch").await;
    drop_files(cx, &[folder.file("big.bin", &"x".repeat(1_200_000))]);
    wait_for_files(&view, cx);
    let label = |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.send_label(cx));
    assert_eq!(label(cx), "Send");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.lock(Finish::Send, Task::ready(()), window, cx);
        });
    });
    assert_eq!(label(cx), "Sending 1.2 MB…");
}

/// Opens a forward of a message to ada@ with `a.pdf`, `logo.png` in its text, and `b.txt`,
/// after `prepare` has changed what the provider has.
async fn open_forward(
    cx: &mut TestAppContext,
    prepare: impl FnOnce(&FakeMailProvider, &mut MessageBody),
) -> (
    Entity<ComposeView>,
    Arc<FakeMailProvider>,
    Core,
    &mut VisualTestContext,
) {
    let (core, provider) =
        core_with_mail(&["ada@example.com", "work@example.com"], vec![answerable()]);
    let names = ["a.pdf", "logo.png", "b.txt"];
    let files = (0..).zip(names).map(|(position, name)| MessageAttachment {
        position,
        file: Attachment::received(Some(name), "", name.len()),
        inline: name == "logo.png",
    });
    let mut body = MessageBody {
        text: "Noon?".to_owned(),
        attachments: Some(files.collect()),
        ..MessageBody::default()
    };
    let store = start(cx, core.clone());
    wait_for_threads(cx, &store, 1).await;
    give_files(&provider);
    prepare(&provider, &mut body);
    provider.set_body("m1", body);
    let thread = store.read_with(cx, |store, _| match store.threads_state() {
        Loadable::Ready(threads) => threads[0].id,
        _ => unreachable!("the threads are loaded"),
    });
    let opening = cx.update(|cx| ComposeView::open_reply(thread, None, ReplyKind::Forward, cx));
    opening.await.unwrap();
    let (view, cx) = newest_window(cx);
    (view, provider, core, cx)
}

fn give_files(provider: &FakeMailProvider) {
    let contents = ["a.pdf", "logo.png", "b.txt"].map(|name| name.as_bytes().to_vec());
    provider.set_files("m1", contents.to_vec());
}

fn one_file(position: u32, name: &str) -> CarriedFiles {
    CarriedFiles {
        account: AccountId::new(1),
        message: "m1".to_owned(),
        files: vec![MessageAttachment {
            position,
            file: Attachment::received(Some(name), "", name.len()),
            inline: false,
        }],
    }
}

fn not_carried(view: &Entity<ComposeView>, cx: &mut VisualTestContext) -> Option<&'static str> {
    view.read_with(cx, |view, _| view.files.not_carried.as_ref().map(|n| n.why))
}

#[gpui::test]
async fn a_forward_takes_its_files_along(cx: &mut TestAppContext) {
    let (view, provider, core, cx) = open_forward(cx, |_, _| {}).await;
    wait_for_files(&view, cx);
    assert_eq!(shown_files(&view, cx), ["a.pdf", "b.txt"]);
    assert_eq!(stored_files(&core), ["a.pdf", "b.txt"]);

    cx.simulate_input("eve@example.com,");
    finish_animations(cx);
    click(cx, "remove-file-0");
    wait_for_files(&view, cx);
    // The copies are the draft's own, so another sender has them too.
    click(cx, "from");
    click(cx, "from-2");
    assert_eq!(shown_files(&view, cx), ["b.txt"]);
    provider.take_calls();
    click(cx, "send");
    wait_until_closed(cx).await;
    let sent = sent(&provider);
    assert!(sent[0].contains("<work@example.com>"), "{}", sent[0]);
    assert!(sent[0].contains("b.txt") && !sent[0].contains("a.pdf"));
}

#[gpui::test]
async fn an_untouched_forward_leaves_no_draft(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_forward(cx, |_, _| {}).await;
    wait_for_files(&view, cx);
    assert_eq!(drafts(&core), 1);
    assert!(!cx.simulate_close(), "the draft is deleted first");
    assert!(!cx.cx.has_pending_prompt());
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 0);
}

#[gpui::test]
async fn an_untouched_forward_leaves_no_draft_when_the_app_quits(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_forward(cx, |_, _| {}).await;
    wait_for_files(&view, cx);
    cx.cx.update(ComposeView::save_all);
    wait_for(cx, |_| drafts(&core) == 0);
}

#[gpui::test]
async fn a_forward_can_be_left_during_the_download(cx: &mut TestAppContext) {
    let (view, _provider, core, cx) = open_forward(cx, |_, _| {}).await;
    wait_for_files(&view, cx);
    let carry = |view: &mut ComposeView, cx: &mut Context<ComposeView>| {
        view.carry_files(one_file(0, "a.pdf"), cx);
        assert!(view.files.is_waiting() && !view.files.is_reading());
    };
    // Saving it waits for the files.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            carry(view, cx);
            view.finish(Finish::Save, window, cx);
        });
    });
    wait_until_closed(cx).await;
    assert_eq!(stored_files(&core), ["a.pdf", "b.txt", "a.pdf"]);

    let (view, cx) = open_window(&mut cx.cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            carry(view, cx);
            assert!(view.may_close(window, cx), "nothing is stored yet");
            view.finish(Finish::Discard, window, cx);
        });
    });
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 1, "only the one saved before");
}

#[gpui::test]
async fn a_chip_taken_off_during_the_download_leaves_its_file_out(cx: &mut TestAppContext) {
    let mut release = None;
    let hold = |provider: &FakeMailProvider, _: &mut MessageBody| {
        release = Some(provider.hold_files());
    };
    let (view, _provider, core, cx) = open_forward(cx, hold).await;
    cx.simulate_input("eve@example.com,");
    assert!(!view.read_with(cx, |view, cx| view.can_send(cx)));
    finish_animations(cx);
    click(cx, "remove-file-0");
    release.unwrap().send(()).unwrap();
    wait_for_files(&view, cx);
    assert_eq!(shown_files(&view, cx), ["b.txt"]);
    assert_eq!(stored_files(&core), ["b.txt"]);
    assert!(view.read_with(cx, |view, cx| view.can_send(cx)));
}

#[gpui::test]
async fn closing_an_untouched_forward_does_not_wait_for_the_download(cx: &mut TestAppContext) {
    let mut release = None;
    let hold = |provider: &FakeMailProvider, _: &mut MessageBody| {
        release = Some(provider.hold_files());
    };
    let (_view, _provider, core, cx) = open_forward(cx, hold).await;
    wait_for(cx, |_| drafts(&core) == 1);
    cx.simulate_close();
    assert!(!cx.cx.has_pending_prompt(), "its files are not writing");
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 0);
}

#[gpui::test]
async fn a_forward_stays_open_when_its_files_fail_while_it_is_saved(cx: &mut TestAppContext) {
    let mut release = None;
    let hold = |provider: &FakeMailProvider, _: &mut MessageBody| {
        release = Some(provider.hold_files());
    };
    let (view, provider, core, cx) = open_forward(cx, hold).await;
    write(&view, "See below", cx);
    cx.simulate_close();
    cx.simulate_prompt_answer("Save Draft");
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.is_busy()));
    provider.go_offline_after(Some(0));
    release.unwrap().send(()).unwrap();
    wait_for(cx, |cx| view.read_with(cx, |view, _| !view.is_busy()));
    assert!(is_open(cx));
    assert!(not_carried(&view, cx).is_some());
    let failed = view.read_with(cx, |view, _| matches!(view.activity, Activity::Failed(..)));
    assert!(!failed, "one bar is enough");

    // Now that the user knows, saving does not ask about the files again.
    cx.simulate_close();
    cx.simulate_prompt_answer("Save Draft");
    wait_until_closed(cx).await;
    assert_eq!(drafts(&core), 1);
    assert!(stored_files(&core).is_empty());
}

#[gpui::test]
async fn files_that_cannot_be_carried_are_tried_again_or_left(cx: &mut TestAppContext) {
    let (view, provider, core, cx) =
        open_forward(cx, |provider, _| provider.go_offline_after(Some(0))).await;
    wait_for_files(&view, cx);
    let offline = network_error().user_message();
    assert_eq!(not_carried(&view, cx), Some(offline));
    let chips = |cx: &mut VisualTestContext| cx.debug_bounds("files").is_some();
    assert!(!chips(cx));
    cx.simulate_input("eve@example.com,");
    let can_send = |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.can_send(cx));
    assert!(!can_send(cx), "nobody may miss that the files are gone");

    click(cx, "retry-files");
    wait_for_files(&view, cx);
    assert_eq!(not_carried(&view, cx), Some(offline));
    click(cx, "leave-files");
    assert!(can_send(cx) && cx.debug_bounds("not-carried").is_none());

    view.update(cx, |view, cx| view.carry_files(one_file(2, "b.txt"), cx));
    wait_for_files(&view, cx);
    cx.run_until_parked();
    provider.go_offline_after(None);
    click(cx, "retry-files");
    wait_for_files(&view, cx);
    assert_eq!(stored_files(&core), ["b.txt"]);
    assert!(can_send(cx) && chips(cx));
}

#[gpui::test]
async fn files_that_are_gone_or_too_large_are_not_tried_again(cx: &mut TestAppContext) {
    let gone = |provider: &FakeMailProvider, _: &mut MessageBody| {
        provider.set_files("m1", vec![]);
    };
    let (view, _provider, _core, cx) = open_forward(cx, gone).await;
    wait_for_files(&view, cx);
    cx.run_until_parked();
    assert!(not_carried(&view, cx).unwrap().contains("deleted"));
    assert!(cx.debug_bounds("retry-files").is_none());
    assert!(cx.debug_bounds("leave-files").is_some());
}

#[gpui::test]
async fn files_over_the_limit_are_not_carried(cx: &mut TestAppContext) {
    let huge = |_: &FakeMailProvider, body: &mut MessageBody| {
        body.attachments.as_mut().unwrap()[0].file.size = 30_000_000;
    };
    let (view, _provider, _core, cx) = open_forward(cx, huge).await;
    wait_for_files(&view, cx);
    cx.run_until_parked();
    assert!(not_carried(&view, cx).unwrap().contains("25 MB"));
    assert!(cx.debug_bounds("retry-files").is_none());
}
