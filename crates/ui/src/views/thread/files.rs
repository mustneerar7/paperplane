//! The files of each message in the thread window: a row of chips under its text, to open and
//! save them.
//!
//! Core downloads a file when it is asked for. The tasks that wait for it belong to the window,
//! so a reload of the thread leaves them alone and closing the window drops them.

use std::path::{Path, PathBuf};

use futures::channel::oneshot;
use futures::{FutureExt as _, TryFutureExt as _};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, SharedString, StatefulInteractiveElement, Styled, Task, Window, actions,
    div, point, px,
};
use paperplane_core::{
    AccountId, CoreError, CoreResult, MessageAttachment, MessageId, name_on_disk,
};

use super::ThreadView;
use crate::bridge;
use crate::keys::{self, shared};
use crate::store::Loadable;
use crate::theme::Theme;
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, CHIP_HEIGHT, IconName, Tooltip, error_bar, file_chip,
    spinning_arrow,
};
use crate::views::layout::{h_flex, v_flex};

const CONTEXT: &str = "ThreadFiles";

actions!(thread_files, [NextFile, PreviousFile, OpenFile, SaveFile]);

pub(super) struct Files {
    account: AccountId,
    /// The message's id at the provider.
    message: String,
    /// In the order they show.
    list: Vec<MessageAttachment>,
    running: Vec<(Job, Task<()>)>,
    failure: Option<Failure>,
    selected: usize,
    focus: FocusHandle,
}

#[derive(Debug, Clone, PartialEq)]
enum Job {
    /// By position, as `Save`.
    Open(u32),
    Save(u32, PathBuf),
    SaveAll(PathBuf),
}

struct Failure {
    message: SharedString,
    /// `None` when trying again cannot help.
    retry: Option<Job>,
}

impl Files {
    fn at(&self, position: u32) -> Option<&MessageAttachment> {
        self.list.iter().find(|file| file.position == position)
    }

    fn is_busy(&self, position: u32) -> bool {
        self.running.iter().any(|(job, _)| match job {
            Job::Open(of) | Job::Save(of, _) => *of == position,
            Job::SaveAll(_) => true,
        })
    }

    fn is_saving_all(&self) -> bool {
        let mut jobs = self.running.iter();
        jobs.any(|(job, _)| matches!(job, Job::SaveAll(_)))
    }

    fn explain(&self, job: &Job, error: &CoreError) -> String {
        let name = |position| self.at(position).map_or("", |file| &file.file.name);
        let what = match job {
            Job::Open(position) => format!("“{}” was not opened.", name(*position)),
            Job::Save(position, _) => format!("“{}” was not saved.", name(*position)),
            Job::SaveAll(_) => "The files were not saved.".to_owned(),
        };
        let why = match error {
            CoreError::NotFound(_) => "The message may have been deleted.",
            CoreError::FileNotSaved(_) => "The disk may be full, or the folder may not allow it.",
            error => error.user_message(),
        };
        format!("{what} {why}")
    }
}

impl ThreadView {
    pub(super) fn bind_file_keys(cx: &mut App) {
        let context = Some(CONTEXT);
        keys::bind(
            [
                shared("right", NextFile, context),
                shared("left", PreviousFile, context),
                shared("enter", OpenFile, context),
                shared("space", OpenFile, context),
                shared("secondary-s", SaveFile, context),
            ],
            cx,
        );
    }

    /// Shows the message's files. A message stored before Paperplane looked for files has no
    /// list, so core is asked for it, which can take a while.
    pub(super) fn load_files(
        &mut self,
        id: MessageId,
        account: AccountId,
        message: String,
        list: Option<Vec<MessageAttachment>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(list) = list {
            self.set_files(id, account, message, list, cx);
            return;
        }
        let list = self.store.read(cx).message_files(account, message.clone());
        bridge::run_core_with(cx, list, move |view: &mut Self, list, cx| match list {
            Ok(list) => view.set_files(id, account, message, list, cx),
            Err(error) => {
                tracing::warn!(message = id.get(), %error, "could not list a message's files");
            }
        })
        .detach();
    }

    fn set_files(
        &mut self,
        id: MessageId,
        account: AccountId,
        message: String,
        mut list: Vec<MessageAttachment>,
        cx: &mut Context<Self>,
    ) {
        if list.is_empty() {
            return;
        }
        // The reader has already seen these in the text.
        list.sort_by_key(|file| file.inline);
        let files = Files {
            account,
            message,
            list,
            running: Vec::new(),
            failure: None,
            selected: 0,
            focus: cx.focus_handle(),
        };
        self.files.insert(id, files);
        cx.notify();
    }

    fn open_file(&mut self, id: MessageId, position: u32, cx: &mut Context<Self>) {
        if self.files.get(&id).is_some_and(|f| !f.is_busy(position)) {
            self.run(id, Job::Open(position), cx);
        }
    }

    fn save_file(&mut self, id: MessageId, position: u32, cx: &mut Context<Self>) {
        let Some(files) = self.files.get(&id) else {
            return;
        };
        let Some(file) = files.at(position) else {
            return;
        };
        if self.save_panel.is_some() || files.is_busy(position) {
            return;
        }
        let downloads = std::env::home_dir().unwrap_or_default().join("Downloads");
        let picked = cx.prompt_for_new_path(&downloads, Some(&name_on_disk(&file.file.name)));
        self.save_where(id, picked, move |path| Some(Job::Save(position, path)), cx);
    }

    fn save_all(&mut self, id: MessageId, cx: &mut Context<Self>) {
        if self.save_panel.is_some() || self.files.get(&id).is_none_or(Files::is_saving_all) {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Save".into()),
        });
        let job = |folders: Vec<PathBuf>| folders.into_iter().next().map(Job::SaveAll);
        self.save_where(id, picked, job, cx);
    }

    /// Runs the `job` for what the user picks in a panel, unless they cancel it.
    fn save_where<T: 'static>(
        &mut self,
        id: MessageId,
        picked: oneshot::Receiver<gpui::Result<Option<T>>>,
        job: impl FnOnce(T) -> Option<Job> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.save_panel = Some(cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                this.save_panel = None;
                match picked {
                    Ok(Ok(Some(picked))) => {
                        if let Some(job) = job(picked) {
                            this.run(id, job, cx);
                        }
                    }
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "could not ask where to save");
                        if let Some(files) = this.files.get_mut(&id) {
                            files.failure = Some(Failure {
                                message: "The save panel could not be opened.".into(),
                                retry: None,
                            });
                        }
                        cx.notify();
                    }
                    _ => {}
                }
            });
        }));
    }

    fn run(&mut self, id: MessageId, job: Job, cx: &mut Context<Self>) {
        let Some(files) = self.files.get_mut(&id) else {
            return;
        };
        files.failure = None;
        let (account, message) = (files.account, files.message.clone());
        let store = self.store.read(cx);
        let path = match job.clone() {
            Job::Open(position) => store.open_file(account, message, position).boxed_local(),
            Job::Save(position, path) => store
                .save_file(account, message, position, path.clone())
                .map_ok(|()| path)
                .boxed_local(),
            Job::SaveAll(folder) => {
                let positions = files.list.iter().map(|file| file.position).collect();
                store
                    .save_files(account, message, positions, folder.clone())
                    .map_ok(|paths| paths.into_iter().next().unwrap_or(folder))
                    .boxed_local()
            }
        };
        let running = job.clone();
        let task = cx.spawn(async move |this, cx| {
            let path = path.await;
            let _ = this.update(cx, |this, cx| this.finish(id, &job, path, cx));
        });
        files.running.push((running, task));
        cx.notify();
    }

    fn finish(
        &mut self,
        id: MessageId,
        job: &Job,
        path: CoreResult<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(files) = self.files.get_mut(&id) else {
            return;
        };
        files.running.retain(|(running, _)| running != job);
        match path {
            Ok(path) => {
                let opens = match job {
                    Job::Open(position) => {
                        files.at(*position).is_some_and(|file| file.file.may_open())
                    }
                    Job::Save(..) | Job::SaveAll(_) => false,
                };
                show(&path, opens, cx);
            }
            Err(error) => {
                tracing::warn!(message = id.get(), %error, "could not open or save a file");
                let gone = matches!(error, CoreError::NotFound(_));
                files.failure = Some(Failure {
                    message: files.explain(job, &error).into(),
                    retry: (!gone).then(|| job.clone()),
                });
            }
        }
        cx.notify();
    }

    fn select_file(&mut self, id: MessageId, by: isize, cx: &mut Context<Self>) {
        if let Some(files) = self.files.get_mut(&id) {
            let last = files.list.len() - 1;
            files.selected = files.selected.saturating_add_signed(by).min(last);
            cx.notify();
        }
    }

    fn selected_file(&self, id: MessageId) -> Option<u32> {
        let files = self.files.get(&id)?;
        files.list.get(files.selected).map(|file| file.position)
    }

    /// Goes to the next message with files, or the one before for -1, and scrolls to them.
    pub(super) fn move_focus(&self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Loadable::Ready(thread) = &self.thread else {
            return;
        };
        let messages = thread.messages.iter().enumerate();
        let rows: Vec<_> = messages
            .filter_map(|(index, m)| Some((index, &self.files.get(&m.id)?.focus)))
            .collect();
        let next = match rows.iter().position(|(_, focus)| focus.is_focused(window)) {
            Some(current) => (current + rows.len()).wrapping_add_signed(by) % rows.len(),
            None if by < 0 => rows.len().saturating_sub(1),
            None => 0,
        };
        let Some((index, focus)) = rows.get(next) else {
            return;
        };
        window.focus(focus, cx);

        // The first item is the room for the title.
        let Some(message) = self.scroll.bounds_for_item(index + 1) else {
            return;
        };
        let (page, offset) = (self.scroll.bounds(), self.scroll.offset());
        // A message ends with its files.
        let end = message.bottom() + offset.y;
        let below_title =
            page.top() + self.title.read(cx).full_height(window) + px(CHIP_HEIGHT * 2.);
        let scrolled = end.min(page.bottom()).max(below_title) - end;
        self.scroll.set_offset(point(offset.x, offset.y + scrolled));
        cx.notify();
    }

    pub(super) fn file_row(
        &self,
        id: MessageId,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let files = self.files.get(&id)?;
        // A click has shown which file it meant.
        let shows_focus = files.focus.is_focused(window) && window.last_input_was_keyboard();
        let chips: Vec<_> = files
            .list
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let selected = shows_focus && index == files.selected;
                chip(
                    id,
                    index,
                    file,
                    selected,
                    files.is_busy(file.position),
                    theme,
                    cx,
                )
            })
            .collect();
        let save_all = (files.list.len() > 1).then(|| {
            Button::new(format!("save-all-{}", id.get()))
                .label("Save all…")
                .variant(ButtonVariant::Ghost)
                .disabled(files.is_saving_all())
                .on_click(cx.listener(move |this, _, _, cx| this.save_all(id, cx)))
        });
        let row = div()
            .debug_selector(|| format!("files-{}", id.get()))
            .key_context(CONTEXT)
            .track_focus(&files.focus)
            .on_action(cx.listener(move |this, _: &NextFile, _, cx| this.select_file(id, 1, cx)))
            .on_action(cx.listener(move |this, _: &PreviousFile, _, cx| {
                this.select_file(id, -1, cx);
            }))
            .on_action(cx.listener(move |this, _: &OpenFile, _, cx| {
                if let Some(position) = this.selected_file(id) {
                    this.open_file(id, position, cx);
                }
            }))
            .on_action(cx.listener(move |this, _: &SaveFile, _, cx| {
                if let Some(position) = this.selected_file(id) {
                    this.save_file(id, position, cx);
                }
            }))
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(chips)
            .children(save_all);
        let failure = files.failure.as_ref().map(|failure| {
            let retry = failure.retry.clone();
            let action = Button::new(format!("file-action-{}", id.get()))
                .label(if retry.is_some() { "Retry" } else { "Dismiss" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(job) = retry.clone() {
                        this.run(id, job, cx);
                    } else if let Some(files) = this.files.get_mut(&id) {
                        files.failure = None;
                        cx.notify();
                    }
                }));
            let message = failure.message.clone();
            error_bar("file-error", message, Some(action), theme)
                .mx_0()
                .mb_0()
                .text_sm()
        });
        Some(v_flex().gap_2().child(row).children(failure))
    }
}

fn chip(
    id: MessageId,
    index: usize,
    file: &MessageAttachment,
    selected: bool,
    busy: bool,
    theme: &Theme,
    cx: &mut Context<ThreadView>,
) -> impl IntoElement + use<> {
    let position = file.position;
    let key = format!("{}-{position}", id.get());
    let name = &file.file.name;
    let tooltip = SharedString::from(if file.file.may_open() {
        format!("Open {name}")
    } else {
        format!("Show {name} in Finder")
    });
    let group = SharedString::from(format!("file-{key}"));
    let end = h_flex().flex_none().size(px(24.)).justify_center();
    let end = if busy {
        let id = format!("loading-{key}");
        end.child(spinning_arrow(id, px(14.), theme.text_muted))
    } else {
        let save = Button::new(format!("save-file-{key}"))
            .icon(IconName::DownloadSimple)
            .variant(ButtonVariant::OnSurface)
            .size(ButtonSize::Small)
            .tooltip(keys::with_label("Save as…", &SaveFile, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.save_file(id, position, cx);
            }));
        end.when(!selected, |this| {
            this.invisible()
                .group_hover(group.clone(), |style| style.visible())
        })
        .child(save)
    };
    let size = u64::try_from(file.file.size).unwrap_or(0);
    file_chip(
        group.clone(),
        name.clone().into(),
        Some(size),
        selected,
        end,
        theme,
    )
    .debug_selector(|| format!("file-{key}"))
    .group(group)
    .when(busy, |this| this.opacity(0.5))
    .when(!busy, |this| this.cursor_pointer())
    .tooltip(move |_, cx| Tooltip::build(tooltip.clone(), cx))
    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
        if let Some(files) = this.files.get_mut(&id) {
            files.selected = index;
        }
        // A double click must not open the file twice.
        if event.click_count() == 1 {
            this.open_file(id, position, cx);
        }
    }))
}

/// Opens the file in its usual app, or shows it in its folder.
#[cfg(not(test))]
fn show(path: &Path, opens: bool, cx: &mut App) {
    if opens {
        cx.open_with_system(path);
    } else {
        cx.reveal_path(path);
    }
}

/// What was shown and whether it was opened, since GPUI's test platform cannot reveal a path.
#[cfg(test)]
#[derive(Default)]
struct Shown(Vec<(PathBuf, bool)>);

#[cfg(test)]
impl gpui::Global for Shown {}

#[cfg(test)]
fn show(path: &Path, opens: bool, cx: &mut App) {
    cx.default_global::<Shown>()
        .0
        .push((path.to_path_buf(), opens));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, size};
    use paperplane_core::test_support::{FakeMailProvider, MailCall};
    use paperplane_core::{Attachment, MessageBody};
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::{builder_with_mail, click, inbox_message, start, wait_for_threads};
    use crate::views::RootView;

    struct Opened {
        cx: VisualTestContext,
        view: Entity<ThreadView>,
        provider: Arc<FakeMailProvider>,
        folder: TempDir,
    }

    impl Opened {
        async fn wait(&mut self, done: impl Fn(&Files) -> bool + 'static) {
            self.cx
                .condition(&self.view, move |view, _| view.files.values().any(&done))
                .await;
            self.cx.run_until_parked();
        }

        /// What was shown since the last time, once nothing is being loaded.
        async fn shown(&mut self) -> Vec<(PathBuf, bool)> {
            self.wait(|files| files.running.is_empty()).await;
            let shown = |_: &mut Window, cx: &mut App| std::mem::take(cx.default_global::<Shown>());
            self.cx.update(shown).0
        }

        fn failure(&mut self) -> Option<String> {
            self.view.read_with(&self.cx, |view, _| {
                let mut failures = view.files.values().filter_map(|f| f.failure.as_ref());
                failures.next().map(|failure| failure.message.to_string())
            })
        }

        fn path(&self, name: &str) -> PathBuf {
            self.folder.path().join(name)
        }
    }

    /// Opens a thread of one message with these files. Each has its own name as its content.
    async fn open(
        cx: &mut TestAppContext,
        text: &str,
        files: &[(&str, bool)],
        lists_files: bool,
    ) -> Opened {
        open_thread(cx, &["m1"], text, files, lists_files).await
    }

    /// Like `open`, with several messages that are all the same.
    async fn open_thread(
        cx: &mut TestAppContext,
        ids: &[&str],
        text: &str,
        files: &[(&str, bool)],
        lists_files: bool,
    ) -> Opened {
        let messages = ids.iter().map(|id| inbox_message(id, "t1", "Hello"));
        let messages = messages.collect();
        let (core, provider) = builder_with_mail(&["ada@example.com"], messages);
        let folder = tempfile::tempdir().unwrap();
        let core = core.opened_files(folder.path().join("opened"));
        let list = (0..).zip(files).map(|(position, (name, inline))| {
            let file = Attachment::received(Some(name), "", name.len());
            MessageAttachment {
                position,
                file,
                inline: *inline,
            }
        });
        let list: Vec<_> = list.collect();
        let body = MessageBody {
            text: text.to_owned(),
            attachments: lists_files.then(|| list.clone()),
            ..MessageBody::default()
        };
        let contents = files.iter().map(|(name, _)| name.as_bytes().to_vec());
        let contents: Vec<_> = contents.collect();
        for id in ids {
            provider.set_body(id, body.clone());
            provider.set_files(id, contents.clone());
        }

        let store = start(cx, core.build().unwrap());
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        click(cx, "thread-1");
        let windows = cx.update(|_, cx| cx.windows());
        let window = windows
            .into_iter()
            .find_map(|window| window.downcast::<ThreadView>())
            .unwrap();
        let view = window.root(cx).unwrap();
        let count = ids.len();
        cx.condition(&view, move |view, _| {
            let is_ready = |body: &&Loadable<_>| matches!(body, Loadable::Ready(_));
            view.bodies.values().filter(is_ready).count() == count
        })
        .await;
        let cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        Opened {
            cx,
            view,
            provider,
            folder,
        }
    }

    /// For what happens outside the window, which `Opened::wait` cannot see.
    fn wait_until(cx: &mut VisualTestContext, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "it never happened");
            cx.background_executor.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    const FILES: &[(&str, bool)] = &[
        ("logo.png", true),
        ("report.pdf", false),
        ("setup.command", false),
    ];

    #[gpui::test]
    async fn a_click_opens_a_document_and_only_reveals_a_program(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", FILES, true).await;
        // The chips can wrap.
        let mut place = |chip| {
            let origin = t.cx.debug_bounds(chip).unwrap().origin;
            (origin.y, origin.x)
        };
        let (report, setup) = (place("file-1-1"), place("file-1-2"));
        assert!(report < setup && setup < place("file-1-0"));

        click(&mut t.cx, "file-1-1");
        let shown = t.shown().await;
        let [(path, true)] = shown.as_slice() else {
            panic!("{shown:?}");
        };
        assert!(path.ends_with("m1/1/report.pdf"));
        assert_eq!(std::fs::read(path).unwrap(), b"report.pdf");

        click(&mut t.cx, "file-1-2");
        let shown = t.shown().await;
        assert!(matches!(shown.as_slice(), [(_, false)]), "{shown:?}");
    }

    #[gpui::test]
    async fn a_download_is_not_started_twice_and_outlasts_a_reload(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", FILES, true).await;
        t.provider.take_calls();
        t.view.update(&mut t.cx, |view, cx| {
            let id = MessageId::new(1);
            view.open_file(id, 1, cx);
            view.open_file(id, 1, cx);
            assert_eq!(view.files[&id].running.len(), 1);
            view.reload(cx);
        });
        assert_eq!(t.shown().await.len(), 1);
        let calls = t.provider.take_calls();
        assert_eq!(calls, [MailCall::Attachments("m1".to_owned(), vec![1])]);
    }

    #[gpui::test]
    async fn files_are_saved_where_the_user_says(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", FILES, true).await;
        let chip = t.cx.debug_bounds("file-1-1").unwrap().center();
        assert!(t.cx.debug_bounds("save-file-1-1").is_none());
        t.cx.simulate_mouse_move(chip, None::<MouseButton>, Modifiers::none());
        click(&mut t.cx, "save-file-1-1");
        let path = t.path("mine.pdf");
        t.cx.simulate_new_path_selection(|folder| {
            assert!(folder.ends_with("Downloads"));
            Some(path.clone())
        });
        t.cx.run_until_parked();
        assert_eq!(t.shown().await, [(path.clone(), false)]);
        assert_eq!(std::fs::read(path).unwrap(), b"report.pdf");

        click(&mut t.cx, "save-all-1");
        let folder = t.folder.path().to_path_buf();
        t.cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files);
            Some(vec![folder])
        });
        t.cx.run_until_parked();
        assert_eq!(t.shown().await, [(t.path("report.pdf"), false)]);
        for (name, _) in FILES {
            assert_eq!(std::fs::read(t.path(name)).unwrap(), name.as_bytes());
        }

        click(&mut t.cx, "save-all-1");
        t.cx.simulate_path_prompt_response(|_| None);
        t.cx.run_until_parked();
        assert_eq!(t.shown().await, [], "cancelled");
        assert_eq!(t.failure(), None);
    }

    #[gpui::test]
    async fn a_failed_open_offers_retry_unless_the_file_is_gone(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", FILES, true).await;
        t.provider.go_offline_after(Some(0));
        click(&mut t.cx, "file-1-1");
        assert_eq!(t.shown().await, []);
        let offline = "“report.pdf” was not opened. Paperplane could not reach the server.";
        assert_eq!(t.failure().as_deref(), Some(offline));
        t.cx.simulate_resize(size(px(480.), px(640.)));
        t.cx.run_until_parked();
        assert!(t.cx.debug_bounds("file-error").unwrap().right() <= px(480. - 32.));

        t.provider.go_offline_after(None);
        click(&mut t.cx, "file-action-1");
        assert_eq!(t.shown().await.len(), 1);
        assert_eq!(t.failure(), None);

        t.provider.set_files("m1", vec![]);
        click(&mut t.cx, "file-1-2");
        assert_eq!(t.shown().await, []);
        let gone = "“setup.command” was not opened. The message may have been deleted.";
        assert_eq!(t.failure().as_deref(), Some(gone));
        click(&mut t.cx, "file-action-1");
        assert_eq!(t.shown().await, [], "dismissed, not tried again");
        assert_eq!(t.failure(), None);
    }

    #[gpui::test]
    async fn a_failed_save_is_tried_again_in_the_same_place(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", FILES, true).await;
        t.view.update(&mut t.cx, |view, cx| {
            view.save_file(MessageId::new(1), 1, cx);
            view.save_file(MessageId::new(1), 2, cx);
        });
        let path = t.path("later/mine.pdf");
        t.cx.simulate_new_path_selection(|_| Some(path.clone()));
        assert!(!t.cx.did_prompt_for_new_path(), "one panel at a time");
        t.cx.run_until_parked();
        assert_eq!(t.shown().await, []);
        let why = "“report.pdf” was not saved. \
            The disk may be full, or the folder may not allow it.";
        assert_eq!(t.failure().as_deref(), Some(why));

        std::fs::create_dir(t.path("later")).unwrap();
        click(&mut t.cx, "file-action-1");
        assert!(!t.cx.did_prompt_for_new_path());
        assert_eq!(t.shown().await, [(path.clone(), false)]);
        assert_eq!(std::fs::read(path).unwrap(), b"report.pdf");
    }

    #[gpui::test]
    async fn closing_the_window_drops_a_download(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", FILES, true).await;
        let release = t.provider.hold_files();
        click(&mut t.cx, "file-1-1");
        let provider = t.provider.clone();
        wait_until(&mut t.cx, || provider.is_holding_files());
        t.view.update(&mut t.cx, |view, cx| view.reload(cx));
        t.cx.run_until_parked();
        let busy = t
            .view
            .read_with(&t.cx, |view, _| view.files[&MessageId::new(1)].is_busy(1));
        assert!(busy && !release.is_canceled(), "a reload leaves it alone");

        drop(t.view);
        t.cx.update(|window, _| window.remove_window());
        wait_until(&mut t.cx, || release.is_canceled());
    }

    #[gpui::test]
    async fn tab_goes_round_the_messages_and_an_error_stays_with_its_own(cx: &mut TestAppContext) {
        let text = "A line\n".repeat(60);
        let mut t = open_thread(cx, &["m1", "m2", "m3"], &text, FILES, true).await;
        t.cx.update(|window, _| window.activate_window());
        // The message whose files have the focus, counted from the top.
        let focused = |t: &mut Opened| {
            let view = t.view.clone();
            t.cx.update(|window, cx| {
                let view = view.read(cx);
                let Loadable::Ready(thread) = &view.thread else {
                    panic!("the thread is open");
                };
                let mut messages = thread.messages.iter();
                messages.position(|m| view.files[&m.id].focus.is_focused(window))
            })
        };
        assert_eq!(focused(&mut t), None);
        for (key, message) in [
            ("tab", 0),
            ("tab", 1),
            ("tab", 2),
            ("tab", 0),
            ("shift-tab", 2),
        ] {
            t.cx.simulate_keystrokes(key);
            assert_eq!(focused(&mut t), Some(message), "{key}");
        }

        t.provider.go_offline_after(Some(0));
        t.cx.simulate_keystrokes("enter");
        t.wait(|files| files.failure.is_some()).await;
        let failed = t.view.read_with(&t.cx, |view, _| {
            let Loadable::Ready(thread) = &view.thread else {
                panic!("the thread is open");
            };
            let messages = thread.messages.iter();
            let failed = messages.map(|m| view.files[&m.id].failure.is_some());
            failed.collect::<Vec<_>>()
        });
        assert_eq!(failed, [false, false, true]);
    }

    #[gpui::test]
    async fn keys_reach_open_and_save_the_files(cx: &mut TestAppContext) {
        let mut t = open(cx, &"A line\n".repeat(100), FILES, true).await;
        t.cx.update(|window, _| window.activate_window());
        let page = t.cx.debug_bounds("messages").unwrap();
        assert!(t.cx.debug_bounds("files-1").unwrap().top() > page.bottom());
        t.cx.simulate_keystrokes("tab");
        t.cx.run_until_parked();
        assert!(t.cx.debug_bounds("files-1").unwrap().bottom() <= page.bottom());
        assert!(t.cx.debug_bounds("save-file-1-1").is_some());

        t.cx.simulate_keystrokes("enter");
        assert!(t.shown().await[0].0.ends_with("report.pdf"));
        t.cx.simulate_keystrokes("right right right left space");
        assert!(t.shown().await[0].0.ends_with("setup.command"));
        t.cx.simulate_keystrokes("left left secondary-s");
        let path = t.path("by key.pdf");
        t.cx.simulate_new_path_selection(|_| Some(path.clone()));
        t.cx.run_until_parked();
        assert_eq!(t.shown().await, [(path, false)]);
    }

    #[gpui::test]
    async fn only_messages_with_files_have_a_row(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", &[], true).await;
        assert!(t.cx.debug_bounds("files-1").is_none());
        t.cx.simulate_keystrokes("tab shift-tab");
    }

    #[gpui::test]
    async fn files_that_are_not_listed_yet_are_asked_for(cx: &mut TestAppContext) {
        let mut t = open(cx, "Dear Ada", &[], false).await;
        let file = MessageAttachment {
            position: 0,
            file: Attachment::received(Some("a.pdf"), "", 5),
            inline: false,
        };
        let body = MessageBody {
            attachments: Some(vec![file]),
            ..MessageBody::default()
        };
        t.provider.set_body("m1", body);
        t.view.update(&mut t.cx, |view, cx| {
            let Loadable::Ready(thread) = &view.thread else {
                panic!("the thread is open");
            };
            let account = thread.account;
            view.load_files(MessageId::new(1), account, "m1".to_owned(), None, cx);
        });
        t.wait(|files| files.list.len() == 1).await;
        assert!(t.cx.debug_bounds("file-1-0").is_some());
        assert!(
            t.cx.debug_bounds("save-all-1").is_none(),
            "there is one file"
        );
    }
}
