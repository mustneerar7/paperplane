//! The window for writing a message: who it is from and to, its subject and its body.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, Focusable,
    InteractiveElement, IntoElement, KeyBinding, MouseButton, ParentElement, Render, SharedString,
    SpringAnimation, Styled, Subscription, TaskExt as _, WeakEntity, Window, WindowBounds,
    WindowOptions, actions, div, px, size,
};
use paperplane_core::{Account, AccountId, Address};

use crate::store::{AppStore, Loadable};
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, Dropdown, IconName, RecipientInput, RecipientInputEvent,
    RichEditor, TextInput, TextInputEvent, icon,
};
use crate::views::layout::{SLIDE, h_flex, v_flex};
use crate::window::{TITLE_BAR_HEIGHT, report_focus, titlebar};

const UNTITLED: &str = "New Message";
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
    _subscriptions: Vec<Subscription>,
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
            cx.observe(&AppStore::global(cx), |this, _, cx| this.check_account(cx)),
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
            _subscriptions: subscriptions,
        };
        view.check_account(cx);
        view
    }

    /// Picks the account the main window shows when there is no sender yet, or when the
    /// sender has signed out.
    fn check_account(&mut self, cx: &mut Context<Self>) {
        let store = AppStore::global(cx);
        let store = store.read(cx);
        if !accounts(store).iter().any(|a| Some(a.id) == self.account) {
            let account = store.selected_account().map(|a| a.id);
            self.set_account(account, cx);
        }
        cx.notify();
    }

    fn set_account(&mut self, account: Option<AccountId>, cx: &mut Context<Self>) {
        self.account = account;
        for field in self.recipient_fields() {
            field.update(cx, |field, cx| field.set_account(account, cx));
        }
        cx.notify();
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

fn accounts(store: &AppStore) -> &[Account] {
    match store.accounts_state() {
        Loadable::Ready(accounts) => accounts,
        Loadable::Loading | Loadable::Failed(_) => &[],
    }
}

/// The sender's address, which opens the list of them.
fn sender(compose: &WeakEntity<ComposeView>, cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let account = compose.upgrade().and_then(|c| c.read(cx).account);
    let email = accounts(store.read(cx))
        .iter()
        .find(|a| Some(a.id) == account)
        .map(|a| SharedString::from(a.email.clone()))
        .unwrap_or_default();
    h_flex()
        .debug_selector(|| "from".to_owned())
        .h(px(24.))
        .px_2()
        // Lines the address up with the other fields.
        .ml(px(-8.))
        .gap_1()
        .rounded(px(6.))
        .hover(move |style| style.bg(theme.surface))
        .child(email)
        .child(icon(IconName::CaretDown, px(12.), theme.text_muted))
        .into_any_element()
}

fn senders(compose: &WeakEntity<ComposeView>, cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let store = AppStore::global(cx);
    let current = compose.upgrade().and_then(|c| c.read(cx).account);
    let entries: Vec<_> = accounts(store.read(cx))
        .iter()
        .map(|account| {
            let (id, email) = (account.id, account.email.clone());
            let compose = compose.clone();
            div()
                .debug_selector(|| format!("from-{}", id.get()))
                .px_2()
                .py_1()
                .rounded(px(6.))
                .truncate()
                .when(current == Some(id), |this| this.bg(theme.surface))
                .hover(move |style| style.bg(theme.surface_hover))
                .child(email)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |menu, _, window, cx| {
                        let _ = compose.update(cx, |compose, cx| {
                            compose.set_account(Some(id), cx);
                        });
                        menu.close(window, cx);
                    }),
                )
        })
        .collect();
    v_flex().p_1().children(entries).into_any_element()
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
        let shows_from = accounts(AppStore::global(cx).read(cx)).len() > 1;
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
            .child(div().flex_1().min_h_0().pt_2().child(self.body.clone()))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, memory_core, start,
        wait_for_threads,
    };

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
        assert!(cx.debug_bounds("from-menu").is_none());

        // Signing the sender out falls back to the account that is left.
        store.update(cx, |store, cx| store.sign_out(AccountId::new(2), cx));
        cx.condition(&view, |view, _| view.account == Some(AccountId::new(1)))
            .await;
        cx.run_until_parked();
        assert!(cx.debug_bounds("from").is_none());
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
