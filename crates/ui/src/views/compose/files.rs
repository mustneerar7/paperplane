//! The files on the message in the compose window: picked or dropped, shown as a row of chips
//! under the body, and taken off again.
//!
//! Core copies a file as soon as it is picked and keeps the copy with the stored draft, so a
//! message without one is stored first. One task adds and removes the files, one at a time:
//! that keeps them in the order they were picked, and gives a removed file's room back before
//! the next one needs it. Leaving the window waits for that task, see `delivery.rs`.
//!
//! A forward starts with the files of its message. They come in one download, all or none, and
//! do not count as something the user wrote.

use std::path::PathBuf;

use futures::FutureExt as _;
use futures::future::Shared;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Context, Div, ExternalPaths, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, PlatformInput, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, actions, div, px,
};
use paperplane_core::{
    AccountId, CarriedFiles, CoreError, CoreResult, DraftAttachment, DraftAttachmentId, DraftId,
    MAX_ATTACHMENTS_SIZE, MessageAttachment,
};

use super::{ComposeView, slide_open};
use crate::actions::AttachFiles;
use crate::file_size::format_size;
use crate::keys::{self, shared};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, CHIP_HEIGHT, IconName, Tooltip, error_bar, file_chip,
};
use crate::views::layout::h_flex;

const CONTEXT: &str = "ComposeFiles";
const GAP: f32 = 6.;
const MAX_LINES: f32 = 3.;
const SIGNED_OUT: &str = "The attached files were deleted when their account signed out.";

actions!(compose_files, [NextFile, PreviousFile, RemoveFile]);

pub(super) struct Files {
    chips: Vec<Chip>,
    last_key: usize,
    /// Adds and removes files until none is waiting.
    pub(super) work: Option<Shared<Task<()>>>,
    picker: Option<Task<()>>,
    /// What went wrong with a file, until it is dismissed.
    pub(super) notice: Option<SharedString>,
    /// How many files the notice is about.
    refused: usize,
    /// The files of the forwarded message that could not be added, until the user tries again
    /// or does without them.
    pub(super) not_carried: Option<NotCarried>,
    /// The account and the remote id of the forwarded message.
    source: Option<(AccountId, String)>,
    /// Counts the chips that show.
    selected: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

struct Chip {
    key: usize,
    state: State,
}

enum State {
    Reading(PathBuf),
    /// On its way from the forwarded message.
    Carried(MessageAttachment),
    Added(DraftAttachment),
    /// No longer shown, but core still has it.
    Removing(DraftAttachment),
}

/// With the keys of the chips it is for.
enum Job {
    Add(usize, PathBuf),
    Carry(Vec<usize>, CarriedFiles),
    Remove(usize, DraftAttachmentId),
}

pub(super) struct NotCarried {
    files: CarriedFiles,
    pub(super) why: &'static str,
    can_retry: bool,
}

impl NotCarried {
    fn new(files: CarriedFiles, error: &CoreError) -> Self {
        let is_gone = matches!(error, CoreError::NotFound(_));
        Self {
            can_retry: !is_gone && files.size() <= MAX_ATTACHMENTS_SIZE,
            why: if is_gone {
                "The original message may have been deleted."
            } else {
                error.user_message()
            },
            files,
        }
    }

    fn message(&self) -> String {
        let what = match self.files.files.as_slice() {
            [file] => format!("“{}” was not added.", file.file.name),
            files => format!("{} files were not added.", files.len()),
        };
        format!("{what} {}", self.why)
    }
}

impl Files {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            chips: Vec::new(),
            last_key: 0,
            work: None,
            picker: None,
            notice: None,
            refused: 0,
            not_carried: None,
            source: None,
            selected: 0,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        }
    }

    fn push(&mut self, state: State) {
        self.last_key += 1;
        self.chips.push(Chip {
            key: self.last_key,
            state,
        });
    }

    pub(super) fn set_added(&mut self, files: Vec<DraftAttachment>) {
        self.chips.clear();
        for file in files {
            self.push(State::Added(file));
        }
    }

    pub(super) fn added(&self) -> Vec<DraftAttachment> {
        let chips = self.chips.iter();
        chips
            .filter_map(|chip| match &chip.state {
                State::Added(file) => Some(file.clone()),
                _ => None,
            })
            .collect()
    }

    /// Whether a file that the user picked is still being read.
    pub(super) fn is_reading(&self) -> bool {
        let mut chips = self.chips.iter();
        chips.any(|chip| matches!(chip.state, State::Reading(_)))
    }

    /// Whether the message may still get a file that it does not have yet.
    pub(super) fn is_waiting(&self) -> bool {
        let mut chips = self.chips.iter();
        let is_carrying = chips.any(|chip| matches!(chip.state, State::Carried(_)));
        self.picker.is_some() || self.is_reading() || is_carrying || self.not_carried.is_some()
    }

    pub(super) fn stop_adding(&mut self) {
        let is_added = |chip: &Chip| !matches!(chip.state, State::Reading(_) | State::Carried(_));
        self.chips.retain(is_added);
    }

    pub(super) fn clear_notice(&mut self) {
        self.notice = None;
        self.refused = 0;
    }

    fn shown(&self) -> impl Iterator<Item = &Chip> {
        let chips = self.chips.iter();
        chips.filter(|chip| !matches!(chip.state, State::Removing(_)))
    }

    /// For Tab, while there is a file to go to.
    pub(super) fn tab_stop(&self) -> Option<FocusHandle> {
        self.shown().next().map(|_| self.focus.clone())
    }

    fn next_job(&self) -> Option<Job> {
        let removed = self.chips.iter().find_map(|chip| match &chip.state {
            State::Removing(file) => Some(Job::Remove(chip.key, file.id)),
            _ => None,
        });
        removed.or_else(|| self.carry_job()).or_else(|| {
            self.chips.iter().find_map(|chip| match &chip.state {
                State::Reading(path) => Some(Job::Add(chip.key, path.clone())),
                _ => None,
            })
        })
    }

    fn carry_job(&self) -> Option<Job> {
        let (account, message) = self.source.clone()?;
        let chips = self.chips.iter();
        let carried = chips.filter_map(|chip| match &chip.state {
            State::Carried(file) => Some((chip.key, file.clone())),
            _ => None,
        });
        let (keys, files): (Vec<_>, Vec<_>) = carried.unzip();
        let carried = CarriedFiles {
            account,
            message,
            files,
        };
        (!keys.is_empty()).then_some(Job::Carry(keys, carried))
    }

    fn take(&mut self, key: usize) -> Option<(usize, Chip)> {
        let index = self.chips.iter().position(|chip| chip.key == key)?;
        Some((index, self.chips.remove(index)))
    }

    fn refuse(&mut self, name: &str, why: &str) {
        self.refused += 1;
        let what = match self.refused {
            1 => format!("“{name}” was not attached."),
            count => format!("{count} files were not attached."),
        };
        self.notice = Some(format!("{what} {why}").into());
    }
}

impl Chip {
    fn name(&self) -> String {
        match &self.state {
            State::Reading(path) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                name.to_string_lossy().into_owned()
            }
            State::Carried(file) => file.file.name.clone(),
            State::Added(file) | State::Removing(file) => file.file.name.clone(),
        }
    }
}

impl ComposeView {
    pub(super) fn bind_file_keys(cx: &mut App) {
        let context = Some(CONTEXT);
        keys::bind(
            [
                shared("right", NextFile, context),
                shared("left", PreviousFile, context),
                shared("backspace", RemoveFile, context),
                shared("delete", RemoveFile, context),
            ],
            cx,
        );
    }

    pub(super) fn pick_files(&mut self, _: &AttachFiles, _: &mut Window, cx: &mut Context<Self>) {
        if self.account.is_none() || self.files.picker.is_some() {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        self.files.picker = Some(cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                this.files.picker = None;
                match picked {
                    Ok(Ok(Some(paths))) => this.add_files(paths, cx),
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "could not ask for files");
                        this.files.notice = Some("The file picker could not be opened.".into());
                    }
                    _ => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.account.is_none() || self.is_busy() {
            return;
        }
        if !self.files.is_reading() {
            self.files.clear_notice();
        }
        for path in paths {
            self.files.push(State::Reading(path));
        }
        self.files.scroll.scroll_to_bottom();
        self.work_on_files(cx);
        cx.notify();
    }

    /// Puts the files of the forwarded message on this one.
    pub(super) fn carry_files(&mut self, carried: CarriedFiles, cx: &mut Context<Self>) {
        if carried.files.is_empty() {
            return;
        }
        self.files.source = Some((carried.account, carried.message));
        for file in carried.files {
            self.files.push(State::Carried(file));
        }
        self.work_on_files(cx);
        cx.notify();
    }

    fn work_on_files(&mut self, cx: &mut Context<Self>) {
        if self.files.work.is_some() {
            return;
        }
        let work = cx.spawn(async move |this, cx| {
            loop {
                let job = this.update(cx, |this, _| {
                    let job = this.files.next_job();
                    if job.is_none() {
                        this.files.work = None;
                    }
                    job
                });
                let Ok(Some(job)) = job else { break };
                let done = match job {
                    Job::Add(key, path) => {
                        let Ok(draft) = this.update(cx, |this, cx| this.stored_draft(cx)) else {
                            break;
                        };
                        let draft = draft.await;
                        this.update(cx, |_, cx| {
                            let copy = draft
                                .map(|id| (id, AppStore::global(cx).read(cx).attach(id, path)));
                            cx.spawn(async move |this, cx| {
                                let added = match copy {
                                    Ok((id, copy)) => match copy.await {
                                        Ok(file) => Ok((id, file)),
                                        Err(error) => Err(error.user_message()),
                                    },
                                    Err(message) => Err(message),
                                };
                                let _ = this.update(cx, |this, cx| this.file_added(key, added, cx));
                            })
                        })
                    }
                    Job::Carry(keys, files) => {
                        let Ok(draft) = this.update(cx, |this, cx| this.stored_draft(cx)) else {
                            break;
                        };
                        let draft = draft.await;
                        this.update(cx, |_, cx| {
                            let copies = draft.map(|id| {
                                let store = AppStore::global(cx);
                                (id, store.read(cx).attach_from_message(id, files.clone()))
                            });
                            cx.spawn(async move |this, cx| {
                                let added = match copies {
                                    Ok((id, copies)) => match copies.await {
                                        Ok(added) => Ok((id, added)),
                                        Err(error) => Err(NotCarried::new(files, &error)),
                                    },
                                    Err(why) => Err(NotCarried {
                                        files,
                                        why,
                                        can_retry: true,
                                    }),
                                };
                                let _ = this
                                    .update(cx, |this, cx| this.files_carried(&keys, added, cx));
                            })
                        })
                    }
                    Job::Remove(key, id) => this.update(cx, |_, cx| {
                        let removal = AppStore::global(cx).read(cx).detach(id);
                        cx.spawn(async move |this, cx| {
                            let removed = removal.await;
                            let _ = this.update(cx, |this, cx| this.file_removed(key, removed, cx));
                        })
                    }),
                };
                match done {
                    Ok(done) => done.await,
                    Err(_) => break,
                }
            }
        });
        self.files.work = Some(work.shared());
    }

    fn file_added(
        &mut self,
        key: usize,
        added: Result<(DraftId, DraftAttachment), &'static str>,
        cx: &mut Context<Self>,
    ) {
        match (self.files.take(key), added) {
            // Signing out deleted the draft in the meantime, and the file with it.
            (_, Ok((draft, _))) if self.draft != Some(draft) => {
                self.files.notice = Some(SIGNED_OUT.into());
            }
            (Some((index, chip)), Ok((_, file))) => {
                let state = State::Added(file);
                self.files.chips.insert(index, Chip { state, ..chip });
            }
            // Its chip was removed while it was read.
            (None, Ok((_, file))) => self.files.push(State::Removing(file)),
            (Some((_, chip)), Err(message)) => self.files.refuse(&chip.name(), message),
            (None, Err(_)) => {}
        }
        self.files_changed(cx);
    }

    fn files_carried(
        &mut self,
        keys: &[usize],
        added: Result<(DraftId, Vec<DraftAttachment>), NotCarried>,
        cx: &mut Context<Self>,
    ) {
        match added {
            // Signing out deleted the draft in the meantime, and the files with it.
            Ok((draft, _)) if self.draft != Some(draft) => {
                for key in keys {
                    self.files.take(*key);
                }
                self.files.notice = Some(SIGNED_OUT.into());
            }
            Ok((_, files)) => self.without_writing(cx, |this, _| {
                for (key, file) in keys.iter().zip(files) {
                    match this.files.take(*key) {
                        Some((index, chip)) => {
                            let state = State::Added(file);
                            this.files.chips.insert(index, Chip { state, ..chip });
                        }
                        // Its chip was removed during the download.
                        None => this.files.push(State::Removing(file)),
                    }
                }
            }),
            Err(mut failed) => {
                // A file whose chip is gone is not wanted any more.
                let mut keys = keys.iter();
                let mut is_wanted = || keys.next().is_some_and(|k| self.files.take(*k).is_some());
                failed.files.files.retain(|_| is_wanted());
                if !failed.files.files.is_empty() {
                    self.files.not_carried = Some(failed);
                }
            }
        }
        self.files_changed(cx);
    }

    fn file_removed(&mut self, key: usize, removed: CoreResult<()>, cx: &mut Context<Self>) {
        if let (Some((index, chip)), Err(error)) = (self.files.take(key), removed) {
            let (name, why) = (chip.name(), error.user_message());
            self.files.notice = Some(format!("“{name}” could not be removed. {why}").into());
            if let State::Removing(file) = chip.state {
                let state = State::Added(file);
                self.files.chips.insert(index, Chip { state, ..chip });
            }
        }
        self.files_changed(cx);
    }

    fn files_changed(&mut self, cx: &mut Context<Self>) {
        // Core stores files as they come and go, so they never wait for a save.
        if let Some(saved) = &mut self.saved {
            saved.attachments = self.files.added();
        }
        cx.notify();
    }

    /// Signing out deleted the draft, and core's copies of its files with it.
    pub(super) fn files_deleted(&mut self) {
        let before = self.files.chips.len();
        self.files
            .chips
            .retain(|chip| matches!(chip.state, State::Reading(_)));
        let not_carried = self.files.not_carried.take();
        if self.files.chips.len() < before || not_carried.is_some() {
            self.files.notice = Some(SIGNED_OUT.into());
        }
    }

    /// `index` counts the chips that show.
    pub(super) fn remove_file(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.files.shown().nth(index).map(|chip| chip.key) else {
            return;
        };
        if let Some((place, chip)) = self.files.take(key)
            && let State::Added(file) = chip.state
        {
            let state = State::Removing(file);
            self.files.chips.insert(place, Chip { key, state });
        }
        let left = self.files.shown().count();
        if index < self.files.selected || self.files.selected >= left {
            self.files.selected = self.files.selected.saturating_sub(1);
        }
        if left == 0 && self.files.focus.is_focused(window) {
            window.focus(&self.body.focus_handle(cx), cx);
        }
        self.work_on_files(cx);
        self.files_changed(cx);
    }

    fn select_file(&mut self, index: usize, cx: &mut Context<Self>) {
        self.files.selected = index.min(self.files.shown().count().saturating_sub(1));
        self.files.scroll.scroll_to_item(self.files.selected);
        cx.notify();
    }

    pub(super) fn attach_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        Button::new("attach")
            .icon(IconName::Paperclip)
            .variant(ButtonVariant::OnSurface)
            .tooltip(keys::with_label("Attach files", &AttachFiles, cx))
            .disabled(self.account.is_none())
            .on_click(cx.listener(|this, _, window, cx| this.pick_files(&AttachFiles, window, cx)))
    }

    /// Takes files dropped anywhere on the window, and marks its edge while they are over it.
    /// Goes on top of everything else, and lets the mouse through.
    pub(super) fn drop_target(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let accent = Theme::get(cx).accent;
        div()
            .debug_selector(|| "drop-target".to_owned())
            .absolute()
            .inset_1()
            .rounded(px(10.))
            // GPUI sees nothing as under the mouse after a key press, until the mouse moves, and a
            // file drag does not count as that. Without this, a file dragged in right after
            // typing could not be dropped.
            .on_drag_move::<ExternalPaths>(|drag, window, cx| {
                if window.last_input_was_keyboard() {
                    let moved = PlatformInput::MouseMove(drag.event.clone());
                    window.defer(cx, |window, cx| {
                        window.dispatch_event(moved, cx);
                    });
                }
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(accent))
            .on_drop(cx.listener(|this, dropped: &ExternalPaths, _, cx| {
                this.add_files(dropped.paths().to_vec(), cx);
            }))
    }

    pub(super) fn file_notice(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let dismiss = Button::new("dismiss")
            .label("Dismiss")
            .on_click(cx.listener(|this, _, _, cx| {
                this.files.clear_notice();
                cx.notify();
            }));
        let notice = self.files.notice.clone()?;
        Some(error_bar("file-notice", notice, Some(dismiss), theme))
    }

    pub(super) fn not_carried_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let failed = self.files.not_carried.as_ref()?;
        let retry = Button::new("retry-files")
            .label("Retry")
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(failed) = this.files.not_carried.take() {
                    this.carry_files(failed.files, cx);
                }
            }));
        let dismiss = Button::new("leave-files")
            .label("Dismiss")
            .on_click(cx.listener(|this, _, _, cx| {
                this.files.not_carried = None;
                cx.notify();
            }));
        let actions = failed.can_retry.then_some(retry).into_iter();
        let actions = actions.chain([dismiss]);
        Some(error_bar("not-carried", failed.message(), actions, theme))
    }

    pub(super) fn file_row(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.files.shown().next()?;
        let focused = self.files.focus.is_focused(window);
        let chips: Vec<_> = self
            .files
            .shown()
            .enumerate()
            .map(|(index, chip)| {
                let selected = focused && index == self.files.selected;
                self::chip(index, chip, selected, theme, cx)
            })
            .collect();
        let added = self.files.added();
        let total = (added.len() > 1).then(|| {
            let size = self.headers(cx).attachments_size();
            format!("{} files · {}", added.len(), format_size(size))
        });
        let row = h_flex()
            .debug_selector(|| "files".to_owned())
            .key_context(CONTEXT)
            .track_focus(&self.files.focus)
            .on_action(cx.listener(|this, _: &NextFile, _, cx| {
                this.select_file(this.files.selected + 1, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousFile, _, cx| {
                this.select_file(this.files.selected.saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveFile, window, cx| {
                this.remove_file(this.files.selected, window, cx);
            }))
            .flex_none()
            .items_end()
            .gap_3()
            .px_4()
            .py_2()
            .child(
                div()
                    .id("file-list")
                    .flex()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .gap(px(GAP))
                    .max_h(px(MAX_LINES * CHIP_HEIGHT + (MAX_LINES - 1.) * GAP))
                    .overflow_y_scroll()
                    .track_scroll(&self.files.scroll)
                    .children(chips),
            )
            .children(total.map(|total| {
                h_flex()
                    .debug_selector(|| "files-total".to_owned())
                    .flex_none()
                    .h(px(CHIP_HEIGHT))
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(total)
            }));
        Some(slide_open("file-row", CHIP_HEIGHT + 16., row).into_any_element())
    }
}

fn chip(
    index: usize,
    chip: &Chip,
    selected: bool,
    theme: &Theme,
    cx: &mut Context<ComposeView>,
) -> impl IntoElement + use<> {
    let name = SharedString::from(chip.name());
    let size = match &chip.state {
        State::Added(DraftAttachment { file, .. })
        | State::Carried(MessageAttachment { file, .. }) => {
            Some(u64::try_from(file.size).unwrap_or(0))
        }
        _ => None,
    };
    let is_added = matches!(chip.state, State::Added(_));
    let remove = Button::new(format!("remove-file-{index}"))
        .icon(IconName::X)
        .variant(ButtonVariant::OnSurface)
        .size(ButtonSize::Small)
        .tooltip("Remove")
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.remove_file(index, window, cx);
        }));
    let tooltip = name.clone();
    file_chip(("file", chip.key), name, size, selected, remove, theme)
        .debug_selector(|| format!("file-{index}"))
        .when(!is_added, |this| this.opacity(0.5))
        .tooltip(move |_, cx| Tooltip::build(tooltip.clone(), cx))
        .on_click(cx.listener(move |this, _, window, cx| {
            window.focus(&this.files.focus, cx);
            this.select_file(index, cx);
        }))
}
