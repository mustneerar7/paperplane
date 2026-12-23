//! The window for writing a message: who it is from and to, its subject and its body. A reply
//! or forward opens with those filled in, from a draft that core prepares, and a saved draft
//! opens as it was left.
//!
//! - This file is the window: its fields, the signature, and how it opens.
//! - `delivery.rs` is how the message leaves it: saved while it is written, then sent, kept as
//!   a draft or discarded.
//! - `files.rs` is the files attached to it.

mod delivery;
mod files;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, SpringAnimation,
    StatefulInteractiveElement, Styled, Subscription, Task, TaskExt as _, WeakEntity, Window,
    WindowBounds, WindowHandle, WindowOptions, actions, div, px, size,
};
use paperplane_core::{
    AccountId, Address, Answer, Block, CoreError, CoreResult, Draft, DraftId, MAX_ATTACHMENTS_SIZE,
    MessageId, MessageKind, ReplyContext, ReplyKind, RichDoc, SavedDraft, SendCheck, Signature,
    SignatureId, ThreadId,
};

use self::delivery::{Activity, Finish, Saving};
use self::files::Files;
use crate::actions::{AttachFiles, OpenSettings};
use crate::file_size::format_size;
use crate::keys::{self, shared};
use crate::store::AppStore;
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, Dropdown, IconName, RecipientInput, RecipientInputEvent,
    RichEditor, RichEditorEvent, TextInput, TextInputEvent, choice, error_bar, format_bar,
    menu_divider, menu_entry, window_controls,
};
use crate::views::layout::{SLIDE, h_flex, v_flex};
use crate::views::send_off;
use crate::views::settings::shown_name;
use crate::window::{TITLE_BAR_HEIGHT, controls_width, moves_window, report_focus, titlebar};

const UNTITLED: &str = "New Message";
const NO_SIGNATURE: &str = "No signature";
const CONTEXT: &str = "Compose";
const ROW_HEIGHT: f32 = 32.;
/// Stands in for the sender while nobody is signed in. Nothing is saved or sent then.
const NO_ACCOUNT: AccountId = AccountId::new(0);

actions!(
    compose,
    [ShowCc, ShowBcc, SendMessage, NextField, PreviousField]
);

/// What a compose window starts with.
enum Opening {
    New,
    Reply(ReplyKind, Answer),
    Saved(SavedDraft),
}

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
    files: Files,
    /// The sender changed, and their default signature is not in the body yet.
    awaits_default: bool,
    /// Where the draft is stored, once it has been.
    draft: Option<DraftId>,
    /// The message before the user wrote anything. Choosing a sender or a signature is not
    /// writing.
    opened: Draft,
    /// Whether the window opened a saved draft, which closing it must not delete.
    reopened: bool,
    /// The message as it was last stored.
    saved: Option<Draft>,
    /// Waits for a pause in the writing.
    autosave: Task<()>,
    saving: Option<Saving>,
    activity: Activity,
    /// Asks whether to send without a subject, or what to do with an unsent message.
    _question: Option<Task<()>>,
    /// Has the focus while the message is on its way, so that no key changes it.
    locked: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

struct Placed {
    /// None for no signature.
    id: Option<SignatureId>,
    name: SharedString,
    blocks: Vec<Block>,
}

impl Placed {
    fn new(signature: &Signature) -> Self {
        let mut doc = RichDoc::default();
        doc.set_signature(Some(&signature.body));
        Self {
            id: Some(signature.id),
            name: shown_name(signature),
            blocks: doc.signature_blocks().cloned().collect(),
        }
    }

    fn none() -> Self {
        Self {
            id: None,
            name: NO_SIGNATURE.into(),
            blocks: Vec::new(),
        }
    }
}

impl ComposeView {
    pub(crate) fn init(cx: &mut App) {
        let context = Some(CONTEXT);
        keys::bind(
            [
                shared("secondary-shift-c", ShowCc, context),
                shared("secondary-shift-b", ShowBcc, context),
                shared("secondary-shift-a", AttachFiles, context),
                shared("secondary-enter", SendMessage, context),
                shared("tab", NextField, context),
                shared("shift-tab", PreviousField, context),
            ],
            cx,
        );
        Self::bind_file_keys(cx);
    }

    pub(crate) fn open(cx: &mut App) {
        Self::open_with(Opening::New, cx);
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
        let answer = store.read(cx).reply_draft(thread, message, kind);
        cx.spawn(async move |cx| {
            let answer = answer.await?;
            cx.update(|cx| Self::open_with(Opening::Reply(kind, answer), cx));
            Ok(())
        })
    }

    /// Opens a saved draft, or brings forward the window that already has it.
    pub(crate) fn open_draft(id: DraftId, cx: &App) -> Task<CoreResult<()>> {
        let draft = AppStore::global(cx).read(cx).draft(id);
        cx.spawn(async move |cx| {
            let draft = draft.await?.ok_or(CoreError::NotFound("draft"))?;
            cx.update(|cx| match Self::window_of(id, cx) {
                Some(window) => {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                }
                None => Self::open_with(Opening::Saved(draft), cx),
            });
            Ok(())
        })
    }

    /// Deletes a saved draft, and closes its window if it has one. One that is being sent
    /// stays.
    pub(crate) fn delete_draft(id: DraftId, cx: &mut App) {
        if let Some(window) = Self::window_of(id, cx) {
            let _ = window.update(cx, |this, window, cx| {
                if !this.is_busy() {
                    this.finish(Finish::Discard, window, cx);
                }
            });
            return;
        }
        let store = AppStore::global(cx);
        let deleted = store.read(cx).delete_draft(id);
        let deleted = cx.spawn(async move |_| deleted.await);
        store.update(cx, |store, cx| store.show_failure(deleted, cx));
    }

    fn windows(cx: &App) -> impl Iterator<Item = WindowHandle<Self>> + use<> {
        let windows = cx.windows().into_iter();
        windows.filter_map(|window| window.downcast::<Self>())
    }

    /// Whether a message is on its way, which quitting could cut off.
    pub(crate) fn is_any_sending(cx: &App) -> bool {
        Self::windows(cx).any(|window| {
            let view = window.read(cx);
            view.is_ok_and(|view| view.activity.is_sending())
        })
    }

    fn window_of(id: DraftId, cx: &App) -> Option<WindowHandle<Self>> {
        Self::windows(cx).find(|window| window.read(cx).is_ok_and(|view| view.draft == Some(id)))
    }

    fn open_with(opening: Opening, cx: &mut App) {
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
                Self::new(opening, window, cx)
            })
        })
        .detach_and_log_err(cx);
    }

    fn new(opening: Opening, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            cx.subscribe_in(&subject, window, |this, subject, event, window, cx| {
                if *event == TextInputEvent::Changed {
                    show_title(subject.read(cx).text(), window);
                    this.written(cx);
                }
            }),
            cx.subscribe(&body, |this, _, event, cx| match event {
                RichEditorEvent::Changed => this.written(cx),
            }),
            cx.observe_in(&AppStore::global(cx), window, |this, _, window, cx| {
                this.check_account(window, cx);
            }),
        ];
        for field in [&to, &cc, &bcc] {
            subscriptions.push(cx.subscribe(field, |this, _, event, cx| match event {
                RecipientInputEvent::Changed => {
                    this.recipients_changed(cx);
                    this.written(cx);
                }
            }));
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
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
            files: Files::new(cx),
            awaits_default: false,
            draft: None,
            opened: Draft::new(NO_ACCOUNT),
            reopened: false,
            saved: None,
            autosave: Task::ready(()),
            saving: None,
            activity: Activity::Idle,
            _question: None,
            locked: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        let mut carried = None;
        match opening {
            Opening::New => {}
            Opening::Reply(
                kind,
                Answer {
                    draft,
                    carried: files,
                },
            ) => {
                carried = Some(files);
                view.fill_in(draft, window, cx);
                // A forward still needs someone to go to.
                if kind != ReplyKind::Forward {
                    window.focus(&view.body.focus_handle(cx), cx);
                }
            }
            Opening::Saved(saved) => view.reopen(saved, window, cx),
        }
        view.check_account(window, cx);
        view.opened = view.message(cx);
        if let Some(files) = carried {
            view.carry_files(files, cx);
        }
        view
    }

    fn reopen(&mut self, saved: SavedDraft, window: &mut Window, cx: &mut Context<Self>) {
        let signature = saved.draft.signature;
        let has_recipients = !saved.draft.to.is_empty();
        self.draft = Some(saved.id);
        self.reopened = true;
        self.saved = Some(saved.draft.clone());
        // Not a new sender, so the draft keeps its signature and does not get the default one.
        self.account = Some(saved.draft.account);
        self.fill_in(saved.draft, window, cx);
        let store = AppStore::global(cx);
        let signatures = store.read(cx).signatures().unwrap_or_default();
        let signature = signatures.iter().find(|s| Some(s.id) == signature);
        let is_empty = self.body.read(cx).doc().signature_blocks().next().is_none();
        self.placed.push(match signature {
            Some(signature) => Placed::new(signature),
            None if is_empty => Placed::none(),
            None => Placed {
                name: "Signature".into(),
                ..Placed::none()
            },
        });
        if has_recipients {
            window.focus(&self.body.focus_handle(cx), cx);
        }
    }

    fn fill_in(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        show_title(&draft.subject, window);
        self.files.set_added(draft.attachments);
        self.original = draft.reply.map(|context| (draft.account, context));
        self.shows_cc = !draft.cc.is_empty();
        self.shows_bcc = !draft.bcc.is_empty();
        let chips = [draft.to, draft.cc, draft.bcc];
        for (field, chips) in self.recipient_fields().iter().zip(chips) {
            field.update(cx, |field, cx| field.set_chips(chips, cx));
        }
        self.recipients_changed(cx);
        self.subject.update(cx, |subject, cx| {
            subject.set_text(draft.subject, window, cx);
        });
        self.body.update(cx, |body, cx| {
            body.set_doc(draft.body, window, cx);
        });
        self.set_account(Some(draft.account), window, cx);
    }

    /// Picks the account the main window shows when there is no sender yet, or when the
    /// sender has signed out.
    fn check_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = AppStore::global(cx);
        let store = store.read(cx);
        if !store.accounts().iter().any(|a| Some(a.id) == self.account) {
            let account = store.selected_account().map(|a| a.id);
            // Signing out deleted the account's drafts.
            self.draft = None;
            self.saved = None;
            self.files_deleted();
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
        self.without_writing(cx, |this, cx| {
            if account != this.account {
                this.awaits_default = true;
            }
            this.account = account;
            for field in this.recipient_fields() {
                field.update(cx, |field, cx| field.set_account(account, cx));
            }
            this.place_default_signature(window, cx);
        });
        self.written(cx);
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
        self.without_writing(cx, |this, cx| {
            this.body.update(cx, |body, cx| {
                body.set_signature(signature.map(|s| &s.body), window, cx);
            });
            this.placed
                .push(signature.map_or_else(Placed::none, Placed::new));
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

    /// The message as it is now, with addresses still being typed.
    fn message(&self, cx: &App) -> Draft {
        let store = AppStore::global(cx);
        let signatures = store.read(cx).signatures().unwrap_or_default();
        let signature = self.shown_signature(cx).and_then(|placed| placed.id);
        Draft {
            body: self.body.read(cx).doc().clone(),
            // One deleted in Settings is still in the text, but can no longer be referred to.
            signature: signature.filter(|id| signatures.iter().any(|s| s.id == *id)),
            ..self.headers(cx)
        }
    }

    /// The message without its body and signature.
    fn headers(&self, cx: &App) -> Draft {
        let [to, cc, bcc] = self
            .recipient_fields()
            .map(|field| field.read(cx).addresses(cx));
        let account = self.account.unwrap_or(NO_ACCOUNT);
        let reply = self.original.clone().map(|(owner, mut context)| {
            // Another account has no such thread.
            if owner != account {
                context.thread_remote_id = None;
            }
            context
        });
        Draft {
            to,
            cc,
            bcc,
            subject: self.subject.read(cx).text().to_owned(),
            reply,
            attachments: self.files.added(),
            ..Draft::new(account)
        }
    }

    fn can_send(&self, cx: &App) -> bool {
        let check = self.headers(cx).send_check();
        let is_complete = matches!(check, SendCheck::Ready | SendCheck::NoSubject);
        self.account.is_some() && !self.is_busy() && !self.files.is_waiting() && is_complete
    }

    /// Makes a change that does not count as the user writing something.
    fn without_writing(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        let untouched = self.message(cx) == self.opened;
        change(self, cx);
        if untouched {
            self.opened = self.message(cx);
        }
    }

    fn next_field(&mut self, _: &NextField, window: &mut Window, cx: &mut Context<Self>) {
        self.move_focus(1, window, cx);
    }

    fn previous_field(&mut self, _: &PreviousField, window: &mut Window, cx: &mut Context<Self>) {
        self.move_focus(-1, window, cx);
    }

    fn move_focus(&self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let fields: Vec<_> = [
            Some(self.to.focus_handle(cx)),
            self.shows_cc.then(|| self.cc.focus_handle(cx)),
            self.shows_bcc.then(|| self.bcc.focus_handle(cx)),
            Some(self.subject.focus_handle(cx)),
            Some(self.body.focus_handle(cx)),
            self.files.tab_stop(),
        ]
        .into_iter()
        .flatten()
        .collect();
        let next = match fields.iter().position(|field| field.is_focused(window)) {
            Some(current) => (current + fields.len()).wrapping_add_signed(by) % fields.len(),
            None => 0,
        };
        window.focus(&fields[next], cx);
    }

    fn send_label(&self, cx: &App) -> SharedString {
        if !self.activity.is_sending() {
            return "Send".into();
        }
        match self.headers(cx).attachments_size() {
            // Uploading this takes a while.
            size if size > 1_000_000 => format!("Sending {}…", format_size(size)).into(),
            _ => "Sending…".into(),
        }
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let send = Button::new("send")
            .label(self.send_label(cx))
            .variant(ButtonVariant::Primary)
            .disabled(!self.can_send(cx))
            .on_click(cx.listener(|this, _, window, cx| this.send(&SendMessage, window, cx)));
        let rehearse = std::env::var_os("PAPERPLANE_SEND_OFF_BUTTON").map(|_| {
            Button::new("rehearse-send-off")
                .label("Play animation")
                .on_click(cx.listener(|this, _, window, cx| {
                    let to = this.headers(cx).to.into_iter().next();
                    send_off::rehearse(to.map(|to| to.email), window, cx);
                }))
        });
        moves_window(h_flex(), cx)
            .flex_none()
            .h(TITLE_BAR_HEIGHT)
            .pl_4()
            .pr(px(16.) + controls_width(window, cx))
            .justify_end()
            // Keeps a click on a button from moving the window.
            .child(h_flex().occlude().gap_2().children(rehearse).child(send))
    }

    fn error_bar(
        &self,
        message: &'static str,
        failed: Finish,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let retry = Button::new("retry")
            .label("Retry")
            .disabled(failed == Finish::Send && !self.can_send(cx))
            .on_click(cx.listener(move |this, _, window, cx| match failed {
                // Checks the message again, which may have changed.
                Finish::Send => this.send(&SendMessage, window, cx),
                Finish::Save | Finish::Discard => this.finish(failed, window, cx),
            }));
        error_bar("send-error", message, Some(retry), theme)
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
                (current == Some(id)).then_some(IconName::Check),
                account.email.clone(),
                theme.text_muted,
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
        // Leaves room for the format buttons in the narrowest window.
        .max_w(px(150.))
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
            (current == id).then_some(IconName::Check),
            name,
            theme.text_muted,
            &theme,
        )
        .on_click(cx.listener(move |menu, _, window, cx| {
            let _ = compose.update(cx, |compose, cx| {
                compose.place_signature(signature.as_ref(), window, cx);
            });
            menu.close(window, cx);
        }))
    });
    let edit = menu_entry(
        "edit-signatures",
        Some(IconName::GearSix),
        "Edit signatures…",
        theme.text_muted,
        &theme,
    )
    .on_click(cx.listener(|menu, _, window, cx| {
        menu.close(window, cx);
        window.dispatch_action(Box::new(OpenSettings), cx);
    }));
    v_flex()
        .p_1()
        .children(entries)
        .child(menu_divider(&theme))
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
fn slide_open(id: &'static str, height: f32, row: gpui::Div) -> impl IntoElement {
    let slide = SpringAnimation::new(SLIDE)
        .to(1.)
        .from(0.)
        .with_epsilon(0.001);
    row.with_spring(id, slide, move |row, open| {
        if open < 1. {
            row.min_h_0().h(px(height * open.max(0.))).overflow_hidden()
        } else {
            row
        }
    })
}

impl Render for ComposeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let shows_from = AppStore::global(cx).read(cx).accounts().len() > 1;
        let more = self.more_recipients(&theme, cx);
        let error = match self.activity {
            Activity::Failed(how, message) => Some(self.error_bar(message, how, &theme, cx)),
            _ => None,
        };
        let too_large = self.headers(cx).attachments_size() > MAX_ATTACHMENTS_SIZE;
        let too_large = too_large.then(|| {
            error_bar(
                "too-large",
                CoreError::TooLarge.user_message(),
                None,
                &theme,
            )
        });
        let notice = self.file_notice(&theme, cx);
        let not_carried = self.not_carried_bar(&theme, cx);
        let files = self.file_row(&theme, window, cx);
        let busy = self.is_busy();
        let content = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .when(shows_from, |this| {
                this.child(row("From", self.from.clone(), &theme))
            })
            .child(row("To", self.to.clone(), &theme).child(more))
            .when(self.shows_cc, |this| {
                this.child(slide_open(
                    "cc-row",
                    ROW_HEIGHT,
                    row("Cc", self.cc.clone(), &theme),
                ))
            })
            .when(self.shows_bcc, |this| {
                this.child(slide_open(
                    "bcc-row",
                    ROW_HEIGHT,
                    row("Bcc", self.bcc.clone(), &theme),
                ))
            })
            .child(row("Subject", self.subject.clone(), &theme))
            .child(
                h_flex()
                    .debug_selector(|| "format-bar".to_owned())
                    .flex_none()
                    .justify_between()
                    .mx_2()
                    .my_1()
                    .p_1()
                    .rounded(px(8.))
                    .bg(theme.surface)
                    .child(format_bar(&self.body, cx))
                    .child(
                        h_flex()
                            .child(self.attach_button(cx))
                            .child(self.signature.clone()),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "body".to_owned())
                    .flex_1()
                    .min_h_0()
                    .child(self.body.clone()),
            )
            .children(files)
            .when(busy, |this| {
                let lock = div().absolute().inset_0().occlude();
                this.opacity(0.5).child(lock.track_focus(&self.locked))
            });
        v_flex()
            .key_context(CONTEXT)
            .when(!busy, |this| {
                this.on_action(cx.listener(Self::show_cc))
                    .on_action(cx.listener(Self::show_bcc))
                    .on_action(cx.listener(Self::pick_files))
                    .on_action(cx.listener(Self::send))
                    .on_action(cx.listener(Self::close))
                    .on_action(cx.listener(Self::next_field))
                    .on_action(cx.listener(Self::previous_field))
            })
            .relative()
            .size_full()
            .bg(theme.background)
            .font_family(BODY_FONT)
            .text_sm()
            .text_color(theme.text)
            .child(self.title_bar(window, cx))
            .children(error)
            .children(too_large)
            .children(not_carried)
            .children(notice)
            .child(content)
            .when(!busy, |this| this.child(self.drop_target(cx)))
            .children(window_controls(window, cx))
    }
}

#[cfg(test)]
mod tests;
