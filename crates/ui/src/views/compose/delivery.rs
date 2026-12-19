//! How a message leaves the compose window.
//!
//! While it is written it is saved as a draft, two seconds after the last change and when the
//! app quits. Only one save runs at a time, because the first one gives the draft its id, and
//! a second one without it would make another draft.
//!
//! In the end it is sent, kept or discarded, which each take the same steps: the window is
//! locked, a save that is still running ends, the work is done, and the window closes. If it
//! fails, everything the user wrote is still here, under a bar with the error and a Retry
//! button.

use std::time::Duration;

use futures::FutureExt as _;
use gpui::{App, Context, FocusHandle, Focusable, PromptLevel, Task, Window};
use paperplane_core::{CoreError, CoreResult, Draft, DraftId, SendCheck};

use super::{CloseMessage, ComposeView, SendMessage};
use crate::store::AppStore;

const AUTOSAVE: Duration = Duration::from_secs(2);

/// How a message is done with, after which its window closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Finish {
    Send,
    Save,
    Discard,
}

pub(super) enum Activity {
    Idle,
    Finishing {
        how: Finish,
        _task: Task<()>,
        /// What had the focus before, and gets it back if it fails.
        focus: Option<FocusHandle>,
    },
    Failed(Finish, &'static str),
}

impl Activity {
    pub(super) fn is_sending(&self) -> bool {
        matches!(
            self,
            Self::Finishing {
                how: Finish::Send,
                ..
            }
        )
    }
}

impl ComposeView {
    /// Saves what was written in the last moments, for when the app quits.
    pub(crate) fn save_all(cx: &mut App) {
        for window in Self::windows(cx) {
            let _ = window.update(cx, |this, _, cx| this.save(cx));
        }
    }

    pub(super) fn is_busy(&self) -> bool {
        matches!(self.activity, Activity::Finishing { .. })
    }

    /// Call after every change to the message. Saves it once the changes pause.
    pub(super) fn written(&mut self, cx: &mut Context<Self>) {
        self.autosave = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE).await;
            let _ = this.update(cx, |this, cx| this.save(cx));
        });
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        // A running save checks for changes when it ends.
        if self.is_busy() || self.saving.is_some() || self.account.is_none() {
            return;
        }
        let message = self.message(cx);
        let is_worth_a_draft = message != self.opened && !message.is_empty();
        let is_saved = self.saved.as_ref() == Some(&message);
        if is_saved || (self.draft.is_none() && !is_worth_a_draft) {
            return;
        }
        let store = AppStore::global(cx);
        let save = store.read(cx).save_draft(self.draft, message.clone());
        let save = cx.spawn(async move |this, cx| {
            let saved = save.await;
            let _ = this.update(cx, |this, cx| this.apply_saved(message, saved, cx));
        });
        self.saving = Some(save.shared());
    }

    fn apply_saved(&mut self, message: Draft, saved: CoreResult<DraftId>, cx: &mut Context<Self>) {
        self.saving = None;
        match saved {
            Ok(id) => {
                self.draft = Some(id);
                if message != self.message(cx) {
                    self.written(cx);
                }
                self.saved = Some(message);
            }
            // The next change tries again, and closing the window says what is wrong.
            Err(error) => tracing::warn!(%error, "could not save a draft"),
        }
    }

    pub(super) fn send(&mut self, _: &SendMessage, window: &mut Window, cx: &mut Context<Self>) {
        if self.account.is_none() {
            return;
        }
        for field in self.recipient_fields() {
            field.update(cx, |field, cx| field.commit(window, cx));
        }
        self.recipients_changed(cx);
        match self.headers(cx).send_check() {
            SendCheck::Ready => self.finish(Finish::Send, window, cx),
            SendCheck::NoSubject => self.ask_about_subject(window, cx),
            SendCheck::NoRecipients => window.focus(&self.to.focus_handle(cx), cx),
            // Its chip is red.
            SendCheck::InvalidAddress => {}
            // The Send button is disabled.
            SendCheck::TooLarge => {}
        }
    }

    fn ask_about_subject(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    this.finish(Finish::Send, window, cx);
                } else {
                    window.focus(&this.subject.focus_handle(cx), cx);
                }
            });
        }));
    }

    pub(super) fn close(&mut self, _: &CloseMessage, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            window.remove_window();
        }
    }

    /// Whether the window can close right now. If not, this does what has to happen first,
    /// and then closes it, unless the user wants to keep writing.
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_busy() {
            return false;
        }
        let message = self.message(cx);
        let is_untouched = message == self.opened;
        let is_stored = self.draft.is_some() || self.saving.is_some();
        if message.is_empty() || (is_untouched && !self.reopened) {
            if is_stored {
                self.finish(Finish::Discard, window, cx);
            }
            return !is_stored;
        }
        if is_untouched {
            let is_saved = self.saving.is_none() && self.saved.as_ref() == Some(&message);
            if !is_saved {
                self.finish(Finish::Save, window, cx);
            }
            return is_saved;
        }
        self.ask_to_save(window, cx);
        false
    }

    fn ask_to_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (question, detail, answers): (_, _, &[&str]) = if self.account.is_some() {
            (
                "Save this message as a draft?",
                "A discarded message can't be brought back.",
                &["Save Draft", "Discard", "Cancel"],
            )
        } else {
            (
                "Discard this message?",
                "Sign in to save it as a draft.",
                &["Discard", "Cancel"],
            )
        };
        let answer = window.prompt(PromptLevel::Warning, question, Some(detail), answers, cx);
        self._question = Some(cx.spawn_in(window, async move |this, cx| {
            let how = match answer.await.ok().and_then(|index| answers.get(index)) {
                Some(&"Save Draft") => Finish::Save,
                Some(&"Discard") => Finish::Discard,
                _ => return,
            };
            let _ = this.update_in(cx, |this, window, cx| this.finish(how, window, cx));
        }));
    }

    pub(super) fn finish(&mut self, how: Finish, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message(cx);
        let saving = self.saving.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            let done = async {
                if let Some(saving) = saving {
                    saving.await;
                }
                let gone = |_| CoreError::Cancelled;
                let store = cx.update(|_, cx| AppStore::global(cx)).map_err(gone)?;
                let draft = this.read_with(cx, |this, _| this.draft).map_err(gone)?;
                if how == Finish::Discard {
                    if let Some(id) = draft {
                        store
                            .read_with(cx, |store, _| store.delete_draft(id))
                            .await?;
                    }
                    return Ok(());
                }
                let save = store.read_with(cx, |store, _| store.save_draft(draft, message));
                let id = save.await?;
                this.update(cx, |this, _| this.draft = Some(id))
                    .map_err(gone)?;
                if how == Finish::Send {
                    store.read_with(cx, |store, _| store.send_draft(id)).await?;
                }
                Ok(())
            };
            let done = done.await;
            let _ = this.update_in(cx, |this, window, cx| this.finished(done, window, cx));
        });
        self.lock(how, task, window, cx);
    }

    pub(super) fn lock(
        &mut self,
        how: Finish,
        task: Task<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activity = Activity::Finishing {
            how,
            _task: task,
            focus: window.focused(cx),
        };
        window.focus(&self.locked, cx);
        cx.notify();
    }

    pub(super) fn finished(
        &mut self,
        done: CoreResult<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = std::mem::replace(&mut self.activity, Activity::Idle);
        let Err(error) = done else {
            window.remove_window();
            return;
        };
        if let Activity::Finishing { how, focus, .. } = before {
            self.activity = Activity::Failed(how, error.user_message());
            if let Some(focus) = focus {
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }
}
