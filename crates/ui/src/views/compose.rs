//! The window for writing a message: who it is from and to, its subject and its body.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, Focusable,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, SharedString,
    SpringAnimation, StatefulInteractiveElement, Styled, Subscription, TaskExt as _, WeakEntity,
    Window, WindowBounds, WindowOptions, actions, div, px, size,
};
use paperplane_core::{AccountId, Address, Block, MessageKind, Signature, SignatureId};

use crate::actions::OpenSettings;
use crate::store::AppStore;
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, Dropdown, RecipientInput, RecipientInputEvent, RichEditor,
    TextInput, TextInputEvent, choice, menu_entry,
};
use crate::views::layout::{SLIDE, h_flex, v_flex};
use crate::views::settings::shown_name;
use crate::window::{TITLE_BAR_HEIGHT, report_focus, titlebar};

const UNTITLED: &str = "New Message";
const NO_SIGNATURE: &str = "No signature";
const CONTEXT: &str = "Compose";
const ROW_HEIGHT: f32 = 32.;

actions!(compose, [ShowCc, ShowBcc]);

pub(crate) struct ComposeView {
    /// The sender. None only while no account is signed in.
    account: Option<AccountId>,
    from: Entity<Dropdown>,
    to: Entity<RecipientInput>,
    cc: Entity<RecipientInput>,
    bcc: Entity<RecipientInput>,
    shows_cc: bool,
    shows_bcc: bool,
    subject: Entity<TextInput>,
    body: Entity<RichEditor>,
    signature: Entity<Dropdown>,
    /// Every signature put into the body so far, the latest last. Comparing the body with
    /// them tells which one it has now, also after an undo, and whether the user edited it.
    placed: Vec<Placed>,
    /// The sender changed, and their default signature is not in the body yet.
    awaits_default: bool,
    _subscriptions: Vec<Subscription>,
}

struct Placed {
    /// None for no signature.
    id: Option<SignatureId>,
    name: SharedString,
    blocks: Vec<Block>,
}

impl ComposeView {
    pub(crate) fn init(cx: &mut App) {
        let context = Some(CONTEXT);
        cx.bind_keys([
            KeyBinding::new("cmd-shift-c", ShowCc, context),
            KeyBinding::new("cmd-shift-b", ShowBcc, context),
        ]);
    }

    pub(crate) fn open(cx: &mut App) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(720.), px(560.)),
                cx,
            ))),
            window_min_size: Some(size(px(480.), px(360.))),
            titlebar: Some(titlebar(UNTITLED)),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                report_focus(window, cx);
                Self::new(window, cx)
            })
        })
        .detach_and_log_err(cx);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let signature = cx.new(|cx| {
            let (shown, listed) = (this.clone(), this.clone());
            Dropdown::new(
                "signature",
                move |cx| current_signature(&shown, cx),
                px(220.),
                move |cx| signatures(&listed, cx),
                window,
                cx,
            )
            .below_right()
        });
        let from = cx.new(|cx| {
            let (shown, listed) = (this.clone(), this);
            Dropdown::new(
                "from",
                move |cx| sender(&shown, cx),
                px(320.),
                move |cx| senders(&listed, cx),
                window,
                cx,
            )
            .below_left()
        });
        let to = cx.new(|cx| RecipientInput::new("to", "Name or email", window, cx));
        let cc = cx.new(|cx| RecipientInput::new("cc", "", window, cx));
        let bcc = cx.new(|cx| RecipientInput::new("bcc", "", window, cx));
        let subject = cx.new(|cx| TextInput::new(window, cx));
        let body = cx.new(|cx| RichEditor::new(window, cx));

        let mut subscriptions = vec![
            cx.subscribe_in(&subject, window, |_, subject, event, window, cx| {
                if *event == TextInputEvent::Changed {
                    let title = subject.read(cx).text().trim();
                    window.set_window_title(if title.is_empty() { UNTITLED } else { title });
                }
            }),
            cx.observe_in(&AppStore::global(cx), window, |this, _, window, cx| {
                this.check_account(window, cx);
            }),
        ];
        for field in [&to, &cc, &bcc] {
            subscriptions.push(cx.subscribe(field, |this, _, event, cx| match event {
                RecipientInputEvent::Changed => this.recipients_changed(cx),
            }));
        }
        window.focus(&to.read(cx).focus_handle(cx), cx);
        let mut view = Self {
            account: None,
            from,
            to,
            cc,
            bcc,
            shows_cc: false,
            shows_bcc: false,
            subject,
            body,
            signature,
            placed: Vec::new(),
            awaits_default: false,
            _subscriptions: subscriptions,
        };
        view.check_account(window, cx);
        view
    }

    /// Picks the account the main window shows when there is no sender yet, or when the
    /// sender has signed out.
    fn check_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = AppStore::global(cx);
        let store = store.read(cx);
        if !store.accounts().iter().any(|a| Some(a.id) == self.account) {
            let account = store.selected_account().map(|a| a.id);
            self.set_account(account, window, cx);
        }
        self.place_default_signature(window, cx);
        cx.notify();
    }

    fn set_account(
        &mut self,
        account: Option<AccountId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if account != self.account {
            self.awaits_default = true;
        }
        self.account = account;
        for field in self.recipient_fields() {
            field.update(cx, |field, cx| field.set_account(account, cx));
        }
        self.place_default_signature(window, cx);
        cx.notify();
    }

    /// Gives a new sender's message their default signature, once the store has loaded the
    /// signatures. One that the user edited stays.
    fn place_default_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = AppStore::global(cx);
        let Some(signatures) = store.read(cx).signatures() else {
            return;
        };
        if !self.awaits_default {
            return;
        }
        self.awaits_default = false;
        let default = signatures
            .iter()
            .find(|s| Some(s.account) == self.account && s.is_default(MessageKind::New))
            .cloned();
        if self.placed.is_empty() || self.unedited_signature(cx).is_some() {
            self.place_signature(default.as_ref(), window, cx);
        }
    }

    fn place_signature(
        &mut self,
        signature: Option<&Signature>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.body.update(cx, |body, cx| {
            body.set_signature(signature.map(|s| &s.body), window, cx);
        });
        self.placed.push(Placed {
            id: signature.map(|s| s.id),
            name: signature.map_or(NO_SIGNATURE.into(), shown_name),
            blocks: self
                .body
                .read(cx)
                .doc()
                .signature_blocks()
                .cloned()
                .collect(),
        });
        cx.notify();
    }

    /// The signature in the body, or `None` once the user has changed or deleted it.
    fn unedited_signature(&self, cx: &App) -> Option<&Placed> {
        let doc = self.body.read(cx).doc();
        if doc.signature_blocks().next().is_none() {
            return self.placed.last().filter(|placed| placed.blocks.is_empty());
        }
        self.placed
            .iter()
            .rev()
            .find(|placed| doc.signature_blocks().eq(&placed.blocks))
    }

    /// The signature in the body, which the user may have edited. `None` without one.
    fn shown_signature(&self, cx: &App) -> Option<&Placed> {
        self.body.read(cx).doc().signature_blocks().next()?;
        self.unedited_signature(cx).or(self.placed.last())
    }

    fn recipient_fields(&self) -> [Entity<RecipientInput>; 3] {
        [self.to.clone(), self.cc.clone(), self.bcc.clone()]
    }

    fn recipients_changed(&mut self, cx: &mut Context<Self>) {
        let fields = self.recipient_fields();
        let mut lists = fields
            .each_ref()
            .map(|field| field.read(cx).chips().to_vec());
        Address::drop_repeats(&mut lists);
        let taken: Vec<_> = lists.iter().flatten().map(Address::key).collect();
        for (field, chips) in fields.iter().zip(lists) {
            field.update(cx, |field, cx| {
                field.set_chips(chips, cx);
                field.set_taken(taken.clone());
            });
        }
        cx.notify();
    }

    fn show_cc(&mut self, _: &ShowCc, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_cc = true;
        window.focus(&self.cc.focus_handle(cx), cx);
        cx.notify();
    }

    fn show_bcc(&mut self, _: &ShowBcc, window: &mut Window, cx: &mut Context<Self>) {
        self.shows_bcc = true;
        window.focus(&self.bcc.focus_handle(cx), cx);
        cx.notify();
    }

    /// The Cc and Bcc buttons, for the rows not shown yet.
    fn more_recipients(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = |id: &'static str, label: &'static str| {
            Button::new(id)
                .label(label)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Small)
        };
        h_flex()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .text_color(theme.text_muted)
            .when(!self.shows_cc, |this| {
                this.child(
                    button("show-cc", "Cc").on_click(
                        cx.listener(|this, _, window, cx| this.show_cc(&ShowCc, window, cx)),
                    ),
                )
            })
            .when(!self.shows_bcc, |this| {
                this.child(button("show-bcc", "Bcc").on_click(
                    cx.listener(|this, _, window, cx| this.show_bcc(&ShowBcc, window, cx)),
                ))
            })
    }
}

/// The sender's address, which opens the list of them.
fn sender(compose: &WeakEntity<ComposeView>, cx: &mut Context<Dropdown>) -> AnyElement {
    let store = AppStore::global(cx);
    let account = compose.upgrade().and_then(|c| c.read(cx).account);
    let mut accounts = store.read(cx).accounts().iter();
    let email = accounts
        .find(|a| Some(a.id) == account)
        .map(|a| SharedString::from(a.email.clone()))
        .unwrap_or_default();
    choice("from", email, Theme::get(cx))
        // Lines the address up with the other fields.
        .ml(px(-8.))
        .into_any_element()
}

fn senders(compose: &WeakEntity<ComposeView>, cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let current = compose.upgrade().and_then(|c| c.read(cx).account);
    let accounts = store.read(cx).accounts().iter();
    let entries: Vec<_> = accounts
        .map(|account| {
            let id = account.id;
            let compose = compose.clone();
            menu_entry(
                format!("from-{}", id.get()),
                account.email.clone(),
                current == Some(id),
                &theme,
            )
            .on_click(cx.listener(move |menu, _, window, cx| {
                let _ = compose.update(cx, |compose, cx| {
                    compose.set_account(Some(id), window, cx);
                });
                menu.close(window, cx);
            }))
        })
        .collect();
    v_flex().p_1().children(entries).into_any_element()
}

/// The signature's name, which opens the list of them.
fn current_signature(compose: &WeakEntity<ComposeView>, cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let compose = compose.upgrade();
    let name = compose.and_then(|compose| Some(compose.read(cx).shown_signature(cx)?.name.clone()));
    choice("signature", name.unwrap_or(NO_SIGNATURE.into()), &theme)
        .max_w(px(220.))
        .text_color(theme.text_muted)
        .into_any_element()
}

fn signatures(compose: &WeakEntity<ComposeView>, cx: &mut Context<Dropdown>) -> AnyElement {
    let Some(view) = compose.upgrade() else {
        return div().into_any_element();
    };
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let current = view
        .read(cx)
        .shown_signature(cx)
        .and_then(|placed| placed.id);
    let account = view.read(cx).account;
    let all = store.read(cx).signatures().unwrap_or_default().iter();
    let mut choices: Vec<_> = all
        .filter(|signature| Some(signature.account) == account)
        .map(|signature| (Some(signature.clone()), shown_name(signature)))
        .collect();
    choices.push((None, NO_SIGNATURE.into()));
    let entries = choices.into_iter().map(|(signature, name)| {
        let id = signature.as_ref().map(|signature| signature.id);
        let compose = compose.clone();
        menu_entry(
            format!("signature-{}", id.map_or(0, SignatureId::get)),
            name,
            current == id,
            &theme,
        )
        .on_click(cx.listener(move |menu, _, window, cx| {
            let _ = compose.update(cx, |compose, cx| {
                compose.place_signature(signature.as_ref(), window, cx);
            });
            menu.close(window, cx);
        }))
    });
    let edit = menu_entry("edit-signatures", "Edit signatures…", false, &theme)
        .text_color(theme.text_muted)
        .on_click(cx.listener(|menu, _, window, cx| {
            menu.close(window, cx);
            window.dispatch_action(Box::new(OpenSettings), cx);
        }));
    v_flex()
        .p_1()
        .children(entries)
        .child(edit)
        .into_any_element()
}

/// A header row. It grows when its content takes more than one line.
fn row(label: &'static str, content: impl IntoElement, theme: &Theme) -> gpui::Div {
    h_flex()
        .items_start()
        .flex_none()
        .min_h(px(ROW_HEIGHT))
        .px_4()
        .gap_3()
        .border_b_1()
        .border_color(theme.divider)
        .child(
            h_flex()
                .h(px(ROW_HEIGHT))
                .flex_none()
                .w(px(56.))
                .text_color(theme.text_muted)
                .child(label),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .min_h(px(ROW_HEIGHT))
                .child(content),
        )
}

/// Opens a row that was just asked for, from no height to its own.
fn slide_open(id: &'static str, row: gpui::Div) -> impl IntoElement {
    let slide = SpringAnimation::new(SLIDE)
        .to(1.)
        .from(0.)
        .with_epsilon(0.001);
    row.with_spring(id, slide, |row, open| {
        if open < 1. {
            row.min_h_0()
                .h(px(ROW_HEIGHT * open.max(0.)))
                .overflow_hidden()
        } else {
            row
        }
    })
}

impl Render for ComposeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let shows_from = AppStore::global(cx).read(cx).accounts().len() > 1;
        let more = self.more_recipients(&theme, cx);
        v_flex()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::show_cc))
            .on_action(cx.listener(Self::show_bcc))
            .size_full()
            .pt(TITLE_BAR_HEIGHT)
            .bg(theme.background)
            .font_family(BODY_FONT)
            .text_sm()
            .text_color(theme.text)
            .when(shows_from, |this| {
                this.child(row("From", self.from.clone(), &theme))
            })
            .child(row("To", self.to.clone(), &theme).child(more))
            .when(self.shows_cc, |this| {
                this.child(slide_open("cc-row", row("Cc", self.cc.clone(), &theme)))
            })
            .when(self.shows_bcc, |this| {
                this.child(slide_open("bcc-row", row("Bcc", self.bcc.clone(), &theme)))
            })
            .child(row("Subject", self.subject.clone(), &theme))
            .child(
                h_flex()
                    .flex_none()
                    .justify_end()
                    .h(px(ROW_HEIGHT))
                    // Lines the button's text up with the fields.
                    .px_2()
                    .child(self.signature.clone()),
            )
            .child(div().flex_1().min_h_0().child(self.body.clone()))
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;
    use gpui::{TestAppContext, VisualTestContext};
    use paperplane_core::{Core, RichDoc};

    use super::*;
    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, memory_core, start,
        wait_for_threads,
    };
    use crate::views::SettingsView;

    fn open(cx: &mut TestAppContext) -> (Entity<ComposeView>, &mut VisualTestContext) {
        start(cx, memory_core());
        open_window(cx)
    }

    fn open_window(cx: &mut TestAppContext) -> (Entity<ComposeView>, &mut VisualTestContext) {
        cx.update(ComposeView::open);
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
        let [to, cc, _] = view.read_with(cx, |view, _| view.recipient_fields());
        assert_eq!(emails(&to, cx), ["ana@example.com", "bo@example.com"]);
        assert_eq!(emails(&cc, cx), ["cy@example.com"]);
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
}
