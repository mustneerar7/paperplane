//! The window for writing a message: who it is from and to, its subject and its body. A reply
//! or forward opens with those filled in, from a draft that core prepares.
//!
//! Sending saves the draft, sends it and closes the window. Until that is done the window is
//! locked, and it cannot be closed either: if the message does not go out, what the user wrote
//! is still here, under a bar with the error and a Retry button.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, PromptLevel, Render, SharedString,
    SpringAnimation, StatefulInteractiveElement, Styled, Subscription, Task, TaskExt as _,
    WeakEntity, Window, WindowBounds, WindowOptions, actions, div, px, size,
};
use paperplane_core::{
    AccountId, Address, Block, CoreError, CoreResult, Draft, DraftId, MessageId, MessageKind,
    ReplyContext, ReplyKind, SendCheck, Signature, SignatureId, ThreadId,
};

use crate::actions::OpenSettings;
use crate::store::AppStore;
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, Dropdown, RecipientInput, RecipientInputEvent, RichEditor,
    TextInput, TextInputEvent, choice, error_bar, menu_entry,
};
use crate::views::layout::{SLIDE, h_flex, v_flex};
use crate::views::settings::shown_name;
use crate::window::{TITLE_BAR_HEIGHT, moves_window, report_focus, titlebar};

const UNTITLED: &str = "New Message";
const NO_SIGNATURE: &str = "No signature";
const CONTEXT: &str = "Compose";
const ROW_HEIGHT: f32 = 32.;

actions!(compose, [ShowCc, ShowBcc, SendMessage]);

pub(crate) struct ComposeView {
    /// The sender. None only while no account is signed in.
    account: Option<AccountId>,
    /// What this message answers or forwards, and the account that has it.
    original: Option<(AccountId, ReplyContext)>,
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
    /// Where the draft is stored, once it has been.
    draft: Option<DraftId>,
    sending: Sending,
    /// Asks whether to send without a subject.
    _question: Option<Task<()>>,
    /// Has the focus while a message is being sent, so that no key changes it.
    locked: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

enum Sending {
    Idle,
    Running {
        _task: Task<()>,
        /// What had the focus before, and gets it back if sending fails.
        focus: Option<FocusHandle>,
    },
    Failed(&'static str),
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
            KeyBinding::new("cmd-enter", SendMessage, context),
        ]);
    }

    pub(crate) fn open(cx: &mut App) {
        Self::open_with(None, cx);
    }

    /// Opens a reply to the message, or to the thread's newest one for `None`, once its draft
    /// is ready. That can take a download, so it can fail.
    pub(crate) fn open_reply(
        thread: ThreadId,
        message: Option<MessageId>,
        kind: ReplyKind,
        cx: &App,
    ) -> Task<CoreResult<()>> {
        let store = AppStore::global(cx);
        let draft = store.read(cx).reply_draft(thread, message, kind);
        cx.spawn(async move |cx| {
            let draft = draft.await?;
            cx.update(|cx| Self::open_with(Some((kind, draft)), cx));
            Ok(())
        })
    }

    fn open_with(reply: Option<(ReplyKind, Draft)>, cx: &mut App) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(720.), px(560.)),
                cx,
            ))),
            window_min_size: Some(size(px(480.), px(360.))),
            titlebar: Some(titlebar(UNTITLED)),
            app_owns_titlebar_drag: true,
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                report_focus(window, cx);
                Self::new(reply, window, cx)
            })
        })
        .detach_and_log_err(cx);
    }

    fn new(reply: Option<(ReplyKind, Draft)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
                    show_title(subject.read(cx).text(), window);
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
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.read_with(cx, |this, _| !this.is_sending())
                .unwrap_or(true)
        });
        window.focus(&to.read(cx).focus_handle(cx), cx);
        let mut view = Self {
            account: None,
            original: None,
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
            draft: None,
            sending: Sending::Idle,
            _question: None,
            locked: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        if let Some((kind, draft)) = reply {
            view.fill_in(kind, draft, window, cx);
        }
        view.check_account(window, cx);
        view
    }

    fn fill_in(
        &mut self,
        kind: ReplyKind,
        draft: Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        show_title(&draft.subject, window);
        self.original = draft.reply.map(|context| (draft.account, context));
        self.shows_cc = !draft.cc.is_empty();
        self.to.update(cx, |to, cx| to.set_chips(draft.to, cx));
        self.cc.update(cx, |cc, cx| cc.set_chips(draft.cc, cx));
        self.recipients_changed(cx);
        self.subject.update(cx, |subject, cx| {
            subject.set_text(draft.subject, window, cx);
        });
        self.body.update(cx, |body, cx| {
            body.set_doc(draft.body, window, cx);
        });
        self.set_account(Some(draft.account), window, cx);
        // A forward still needs someone to go to.
        if kind != ReplyKind::Forward {
            window.focus(&self.body.focus_handle(cx), cx);
        }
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
        let kind = if self.original.is_some() {
            MessageKind::Reply
        } else {
            MessageKind::New
        };
        let default = signatures
            .iter()
            .find(|s| Some(s.account) == self.account && s.is_default(kind))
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

    fn is_sending(&self) -> bool {
        matches!(self.sending, Sending::Running { .. })
    }

    /// The message without its body, with addresses still being typed. `None` while no account
    /// is signed in.
    fn headers(&self, cx: &App) -> Option<Draft> {
        let [to, cc, bcc] = self
            .recipient_fields()
            .map(|field| field.read(cx).addresses(cx));
        let account = self.account?;
        let reply = self.original.clone().map(|(owner, mut context)| {
            // Another account has no such thread.
            if owner != account {
                context.thread_remote_id = None;
            }
            context
        });
        Some(Draft {
            to,
            cc,
            bcc,
            subject: self.subject.read(cx).text().to_owned(),
            reply,
            ..Draft::new(account)
        })
    }

    fn can_send(&self, cx: &App) -> bool {
        let check = self.headers(cx).map(|draft| draft.send_check());
        !self.is_sending() && matches!(check, Some(SendCheck::Ready | SendCheck::NoSubject))
    }

    fn send(&mut self, _: &SendMessage, window: &mut Window, cx: &mut Context<Self>) {
        for field in self.recipient_fields() {
            field.update(cx, |field, cx| field.commit(window, cx));
        }
        self.recipients_changed(cx);
        let Some(headers) = self.headers(cx) else {
            return;
        };
        let draft = Draft {
            body: self.body.read(cx).doc().clone(),
            signature: self.shown_signature(cx).and_then(|placed| placed.id),
            ..headers
        };
        match draft.send_check() {
            SendCheck::Ready => self.deliver(draft, window, cx),
            SendCheck::NoSubject => self.ask_about_subject(draft, window, cx),
            SendCheck::NoRecipients => window.focus(&self.to.focus_handle(cx), cx),
            // Its chip is red.
            SendCheck::InvalidAddress => {}
        }
    }

    fn ask_about_subject(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            "Send this message without a subject?",
            None,
            &["Send", "Cancel"],
            cx,
        );
        self._question = Some(cx.spawn_in(window, async move |this, cx| {
            let send = answer.await == Ok(0);
            let _ = this.update_in(cx, |this, window, cx| {
                if send {
                    this.deliver(draft, window, cx);
                } else {
                    window.focus(&this.subject.focus_handle(cx), cx);
                }
            });
        }));
    }

    fn deliver(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let saved = AppStore::global(cx).read(cx).save_draft(self.draft, draft);
        let task = cx.spawn_in(window, async move |this, cx| {
            let sent = async {
                let id = saved.await?;
                this.update(cx, |this, cx| {
                    this.draft = Some(id);
                    AppStore::global(cx).read(cx).send_draft(id)
                })
                .map_err(|_| CoreError::Cancelled)?
                .await
            };
            let sent = sent.await;
            let _ = this.update_in(cx, |this, window, cx| this.delivered(sent, window, cx));
        });
        self.lock(task, window, cx);
    }

    fn lock(&mut self, task: Task<()>, window: &mut Window, cx: &mut Context<Self>) {
        let focus = window.focused(cx);
        self.sending = Sending::Running { _task: task, focus };
        window.focus(&self.locked, cx);
        cx.notify();
    }

    fn delivered(&mut self, sent: CoreResult<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Err(error) = sent else {
            self.sending = Sending::Idle;
            window.remove_window();
            return;
        };
        let before = std::mem::replace(&mut self.sending, Sending::Failed(error.user_message()));
        if let Sending::Running {
            focus: Some(focus), ..
        } = before
        {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let label = if self.is_sending() {
            "Sending…"
        } else {
            "Send"
        };
        let send = Button::new("send")
            .label(label)
            .variant(ButtonVariant::Primary)
            .disabled(!self.can_send(cx))
            .on_click(cx.listener(|this, _, window, cx| this.send(&SendMessage, window, cx)));
        moves_window(h_flex())
            .flex_none()
            .h(TITLE_BAR_HEIGHT)
            .px_4()
            .justify_end()
            // Keeps a click on the button from moving the window.
            .child(div().occlude().child(send))
    }

    fn error_bar(
        &self,
        message: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let retry = Button::new("retry")
            .disabled(!self.can_send(cx))
            .on_click(cx.listener(|this, _, window, cx| this.send(&SendMessage, window, cx)));
        error_bar("send-error", message, retry, theme)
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

fn show_title(subject: &str, window: &mut Window) {
    let title = subject.trim();
    window.set_window_title(if title.is_empty() { UNTITLED } else { title });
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
        let error = match self.sending {
            Sending::Failed(message) => Some(self.error_bar(message, &theme, cx)),
            _ => None,
        };
        let sending = self.is_sending();
        let content = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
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
            .child(
                div()
                    .debug_selector(|| "body".to_owned())
                    .flex_1()
                    .min_h_0()
                    .child(self.body.clone()),
            )
            .when(sending, |this| {
                let lock = div().absolute().inset_0().occlude();
                this.opacity(0.5).child(lock.track_focus(&self.locked))
            });
        v_flex()
            .key_context(CONTEXT)
            .when(!sending, |this| {
                this.on_action(cx.listener(Self::show_cc))
                    .on_action(cx.listener(Self::show_bcc))
                    .on_action(cx.listener(Self::send))
            })
            .size_full()
            .bg(theme.background)
            .font_family(BODY_FONT)
            .text_sm()
            .text_color(theme.text)
            .child(self.title_bar(cx))
            .children(error)
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use futures::executor::block_on;
    use gpui::{TestAppContext, VisualContext, VisualTestContext};
    use paperplane_core::test_support::{FakeMailProvider, MailCall};
    use paperplane_core::{Core, MessageBody, NewMessage, ReplyHeaders, RichDoc};

    use super::*;
    use crate::store::Loadable;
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
        let Some(MailCall::Send(raw, thread)) =
            calls.iter().find(|c| matches!(c, MailCall::Send(..)))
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
        let draft = view.read_with(cx, |view, cx| view.headers(cx).unwrap());
        assert_eq!(draft.reply.unwrap().thread_remote_id, None);
        assert!(body_text(&view, cx).starts_with("\nA.\n\n---------- Forwarded message"));
    }

    #[gpui::test]
    async fn a_reply_from_another_account_leaves_the_thread(cx: &mut TestAppContext) {
        let (view, _provider, cx) = open_answer(cx, ReplyKind::Reply).await;
        let thread = |cx: &mut VisualTestContext| {
            let draft = view.read_with(cx, |view, cx| view.headers(cx).unwrap());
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

    async fn wait_until_closed(cx: &mut VisualTestContext) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while is_open(cx) {
            assert!(Instant::now() < deadline, "the window never closed");
            cx.background_executor.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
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
        cx.condition(&view, |view, _| matches!(view.sending, Sending::Failed(_)))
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
                view.lock(Task::ready(()), window, cx);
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
                view.delivered(Err(network_error()), window, cx);
            });
        });
        assert!(cx.simulate_close());
    }

    #[gpui::test]
    async fn send_needs_valid_recipients(cx: &mut TestAppContext) {
        let (view, provider, _core, cx) = open_filled(cx, "", "Lunch").await;
        let can_send =
            |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.can_send(cx));
        assert!(!can_send(cx));
        cx.simulate_input("bo");
        assert!(!can_send(cx));
        click(cx, "send");
        cx.simulate_keystrokes("cmd-enter");
        let to = view.read_with(cx, |view, _| view.to.clone());
        assert_eq!(emails(&to, cx), ["bo"], "what is wrong shows as a chip");
        assert!(!view.read_with(cx, |view, _| view.is_sending()));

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
        assert!(!view.read_with(cx, |view, _| view.is_sending()));
        cx.simulate_input("Lunch");
        let subject = view.read_with(cx, |view, cx| view.subject.read(cx).text().to_owned());
        assert_eq!(subject, "Lunch", "the subject has the focus");

        cx.simulate_keystrokes("cmd-a backspace cmd-enter");
        assert!(sent(&provider).is_empty());
        cx.simulate_prompt_answer("Send");
        wait_until_closed(cx).await;
        assert_eq!(sent(&provider).len(), 1);
    }
}
