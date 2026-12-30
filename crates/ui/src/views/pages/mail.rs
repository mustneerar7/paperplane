use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, PromptLevel, Render, RenderOnce, Rgba,
    SharedString, SpringAnimation, StatefulInteractiveElement, Styled, Subscription, Task,
    UniformListScrollHandle, Window, div, px, uniform_list,
};
use jiff::ZonedDateTime;
use paperplane_core::{
    Address, Block, BlockRole, Draft, DraftId, Label, ReplyKind, SavedDraft, SystemLabel,
    ThreadAction, ThreadId, ThreadSummary, Timestamp,
};

use crate::actions::{Search, ToggleTheme};
use crate::dates;
use crate::keys;
use crate::store::{AppStore, Loadable};
use crate::theme::Theme;
use crate::views::components::{
    BarContent, Button, ButtonVariant, Dropdown, IconName, NavIcon, icon,
};
use crate::views::compose::ComposeView;
use crate::views::label_menu::{LabelMenu, label_button};
use crate::views::layout::{SLIDE, h_flex, page_layout, v_flex};
use crate::views::list_options::list_options;
use crate::views::navigation::label_look;
use crate::views::pull_to_refresh::{PullToRefresh, pull_to_refresh};
use crate::views::search_field::{FIELD_WIDTH, SearchField};
use crate::views::sync_warning::SyncWarning;
use crate::views::thread::{ThreadView, subject_label};

fn theme_toggle(theme: &Theme) -> Button {
    let icon = if theme.is_dark {
        IconName::Sun
    } else {
        IconName::Moon
    };
    Button::new("toggle-theme")
        .icon(icon)
        .variant(ButtonVariant::Ghost)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx))
}

/// How near the end of the list the next page is asked for, in rows.
const LOAD_AHEAD: usize = 30;

const ROW_HEIGHT: Pixels = px(32.);
const PREVIEW_HEIGHT: Pixels = px(18.);
/// The room a row keeps for who it is from, before the subject.
const WHO_WIDTH: Pixels = px(168.);
const WHO_GAP: Pixels = px(16.);
/// The dot of an unread or starred thread, before all of that.
const DOT_WIDTH: Pixels = px(7.);
const DOT_GAP: Pixels = px(12.);
/// Beside that dot, one for each of the thread's labels, in a column as wide as
/// `MAX_LABEL_DOTS` of them (or fewer when the account has fewer labels), so senders line up.
const LABEL_DOT: Pixels = px(6.);
const LABEL_DOT_GAP: Pixels = px(3.);
const MAX_LABEL_DOTS: usize = 3;
const LABELS_GAP: Pixels = px(6.);
/// The paperclip before the date of a thread with files.
const ATTACHMENT_ICON: Pixels = px(12.);

const ACTION_SIZE: Pixels = px(28.);
const ACTIONS_GAP: Pixels = px(8.);

const SCROLL_END: Duration = Duration::from_millis(120);

/// The threads of the selected label, or those that a search found. Drafts saved here go above
/// those of the provider.
pub(crate) struct MailPage {
    store: Entity<AppStore>,
    /// In place of the title while a search is open.
    search: Option<Entity<SearchField>>,
    warning: Entity<SyncWarning>,
    options: Entity<Dropdown>,
    refresh: Entity<PullToRefresh>,
    _subscriptions: Vec<Subscription>,
}

impl MailPage {
    /// `home` gets the focus back from a search that ends.
    pub(crate) fn new(home: FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let refresh = cx.new(PullToRefresh::new);
        let subscriptions = vec![
            cx.observe_in(&store, window, move |this, store, window, cx| {
                if store.read(cx).search_text().is_none()
                    && let Some(field) = this.search.take()
                    && field.read(cx).is_focused(window, cx)
                {
                    home.focus(window, cx);
                }
                cx.notify();
            }),
            cx.observe(&refresh, |_, _, cx| cx.notify()),
        ];
        Self {
            store,
            search: None,
            warning: cx.new(|cx| SyncWarning::new(window, cx)),
            options: cx.new(|cx| list_options(window, cx)),
            refresh,
            _subscriptions: subscriptions,
        }
    }

    /// Opens the search field, or goes back to it with its text selected.
    pub(crate) fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store.update(cx, |store, cx| store.open_search(cx)) {
            return;
        }
        let field = self
            .search
            .get_or_insert_with(|| cx.new(|cx| SearchField::new(window, cx)))
            .clone();
        field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }
}

impl Render for MailPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let store = self.store.read(cx);
        let look = store.selected_label().map(label_look);
        let (name, icon) = look.map_or(("Inbox".into(), IconName::Tray.into()), |l| {
            (l.name, l.icon)
        });

        let drafts = store.listed_drafts().len();
        let content = match store.threads_state() {
            Loadable::Ready(threads) if drafts + threads.len() > 0 => {
                // An id for each label and search gives each its own scroll position.
                let id = match (store.search_query(), store.selected_label()) {
                    (Some(query), _) => format!("search-{query}"),
                    (None, label) => format!("threads-{}", label.map_or(0, |l| l.id.get())),
                };
                let list = ThreadList {
                    id: id.into(),
                    store: self.store.clone(),
                    refresh: self.refresh.clone(),
                    label: store.selected_label().and_then(Label::system),
                    count: drafts + threads.len(),
                    previews: 1.,
                };
                let previews = if store.shows_previews() { 1. } else { 0. };
                let slide = SpringAnimation::new(SLIDE).to(previews).with_epsilon(0.001);
                list.with_spring("previews", slide, |list, previews| ThreadList {
                    previews,
                    ..list
                })
                .into_any_element()
            }
            Loadable::Ready(_) if let Some(query) = store.search_query() => {
                nothing_found(query, &theme).into_any_element()
            }
            Loadable::Ready(_) => {
                let ask = store.can_load_more();
                let fetching = ask || store.is_fetching_older();
                let text = if let Some(problem) = store.sync_problem() {
                    problem.message().to_owned()
                } else if store.is_syncing() || fetching {
                    "Getting your mail…".into()
                } else {
                    format!("Nothing in {name}")
                };
                // With no list to scroll to its end, older mail is asked for at once.
                if ask {
                    let store = self.store.clone();
                    cx.defer(move |cx| store.update(cx, |store, cx| store.load_more(cx)));
                }
                let page = placeholder(icon, text, &theme);
                pull_to_refresh(&self.refresh, || true, page, window, cx).into_any_element()
            }
            Loadable::Failed(message) => {
                placeholder(icon, message.clone(), &theme).into_any_element()
            }
            // Loading takes a moment, so a message would only flash.
            Loadable::Loading => div().flex_1().into_any_element(),
        };
        let trailing = h_flex()
            .flex_none()
            .gap_1()
            .child(self.warning.clone())
            .children(self.search.is_none().then(|| {
                let tooltip = keys::label(&Search, cx)
                    .map_or_else(|| "Search".to_owned(), |keys| format!("Search ({keys})"));
                div().occlude().child(
                    Button::new("search")
                        .icon(IconName::MagnifyingGlass)
                        .variant(ButtonVariant::Ghost)
                        .tooltip(tooltip)
                        .on_click(cx.listener(|this, _, window, cx| this.search(window, cx))),
                )
            }))
            // Pressing it must not drag the window.
            .child(div().occlude().child(theme_toggle(&theme)))
            .child(self.options.clone())
            .into_any_element();
        let bar = match &self.search {
            Some(field) => BarContent::Centered(field.clone().into_any_element(), FIELD_WIDTH),
            None => BarContent::Title(name),
        };
        page_layout(bar, Some(trailing), v_flex().child(content), window, cx)
    }
}

fn placeholder(icon: NavIcon, text: impl Into<SharedString>, theme: &Theme) -> gpui::Div {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .text_color(theme.text_muted)
        .child(icon.render(px(40.), theme.text_muted))
        .child(text.into())
}

fn nothing_found(query: &str, theme: &Theme) -> gpui::Div {
    let glass = icon(IconName::MagnifyingGlass, px(40.), theme.text_muted);
    v_flex()
        .debug_selector(|| "nothing-found".to_owned())
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .px_8()
        .text_color(theme.text_muted)
        .child(glass)
        .child(
            div()
                .max_w_full()
                .truncate()
                .child(format!("No titles match “{query}”")),
        )
        .child(
            div()
                .text_sm()
                .child("Only mail on this computer is searched."),
        )
}

#[derive(IntoElement)]
struct ThreadList {
    id: SharedString,
    store: Entity<AppStore>,
    refresh: Entity<PullToRefresh>,
    label: Option<SystemLabel>,
    count: usize,
    /// How much of each preview shows, from 0 to 1.
    previews: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowId {
    Thread(ThreadId),
    Draft(DraftId),
}

impl RowId {
    /// Tells the parts of this row from those of the others.
    fn name(self) -> String {
        match self {
            Self::Thread(id) => id.get().to_string(),
            Self::Draft(id) => format!("draft-{}", id.get()),
        }
    }
}

struct ListState {
    handle: UniformListScrollHandle,
    row_height: Pixels,
    hovered: Option<RowId>,
    /// Running while the list scrolls, when rows only pass under the pointer.
    scrolling: Option<Task<()>>,
}

impl ListState {
    fn hover(&mut self, id: RowId, is_hovered: bool, cx: &mut Context<Self>) {
        // Moving between rows, the new one can report before the old one.
        if is_hovered {
            self.hovered = Some(id);
        } else if self.hovered == Some(id) {
            self.hovered = None;
        }
        cx.notify();
    }

    fn on_scroll(&mut self, cx: &mut Context<Self>) {
        self.scrolling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SCROLL_END).await;
            let _ = this.update(cx, |this, cx| {
                this.scrolling = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Keeps the same rows in view when the height of every row changes.
    fn resize_rows(&mut self, row_height: Pixels) {
        if self.row_height != row_height {
            let handle = self.handle.0.borrow().base_handle.clone();
            let mut offset = handle.offset();
            offset.y *= row_height / self.row_height;
            handle.set_offset(offset);
            self.row_height = row_height;
        }
    }
}

impl RenderOnce for ThreadList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            store,
            refresh,
            label,
            count,
            previews,
        } = self;
        // The list lays rows out in whole device pixels, and the scroll has to match that.
        let row_height = window.pixel_snap(ROW_HEIGHT + PREVIEW_HEIGHT * previews);
        let list = window.use_keyed_state(format!("{id}-state"), cx, |_, _| ListState {
            handle: UniformListScrollHandle::new(),
            row_height,
            hovered: None,
            scrolling: None,
        });
        let menu = window.use_keyed_state(format!("{id}-labels"), cx, |_, _| LabelMenu::default());
        // A row keeps its actions out while its label menu is open, wherever the pointer is.
        let labeling = menu.read(cx).open_for().map(RowId::Thread);
        let pulling = refresh.read(cx).is_moving();
        let (handle, active) = list.update(cx, |list, _| {
            list.resize_rows(row_height);
            let still = list.scrolling.is_none() && !pulling;
            let active = labeling.or(list.hovered).filter(|_| still);
            (list.handle.clone(), active)
        });
        let (scrolled, scrolled_menu) = (list.clone(), menu.clone());
        let scroll = handle.0.borrow().base_handle.clone();
        let list = uniform_list(id, count, move |range, _, cx: &mut App| {
            if range.end + LOAD_AHEAD >= count && store.read(cx).can_load_more() {
                // The store cannot change while the list is being drawn.
                let store = store.clone();
                cx.defer(move |cx| store.update(cx, |store, cx| store.load_more(cx)));
            }
            let drafts = store.read(cx).listed_drafts().iter().cloned();
            let Loadable::Ready(threads) = store.read(cx).threads_state() else {
                return vec![];
            };
            let now = ZonedDateTime::now();
            let threads = threads.iter().cloned();
            let items = drafts.map(Item::Draft).chain(threads.map(Item::Thread));
            items
                .skip(range.start)
                .take(range.len())
                .map(|item| {
                    let id = item.id();
                    let row = Row {
                        date: dates::short(item.date(), &now).into(),
                        item,
                        label,
                        previews,
                        actions: 0.,
                        list: list.clone(),
                        menu: menu.clone(),
                    };
                    let actions = if active == Some(id) { 1. } else { 0. };
                    let slide = SpringAnimation::new(SLIDE).to(actions).with_epsilon(0.001);
                    let id = SharedString::from(format!("actions-{}", id.name()));
                    row.with_spring(id, slide, |row, actions| Row { actions, ..row })
                })
                .collect()
        })
        .on_scroll(move |_, _, cx| {
            scrolled.update(cx, |list, cx| list.on_scroll(cx));
            scrolled_menu.update(cx, |menu, cx| menu.close(cx));
        })
        .track_scroll(&handle)
        .flex_1()
        .min_h_0()
        // Lines the unread dots up with the title.
        .px_5()
        .py_2()
        .debug_selector(|| "threads".to_owned());
        let at_top = move || scroll.offset().y >= px(0.);
        pull_to_refresh(&refresh, at_top, list, window, cx)
    }
}

enum Item {
    Thread(ThreadSummary),
    Draft(SavedDraft),
}

impl Item {
    fn id(&self) -> RowId {
        match self {
            Self::Thread(thread) => RowId::Thread(thread.id),
            Self::Draft(draft) => RowId::Draft(draft.id),
        }
    }

    fn date(&self) -> Timestamp {
        match self {
            Self::Thread(thread) => thread.last_message_at,
            Self::Draft(draft) => draft.updated_at,
        }
    }

    /// Who the row is from, or to.
    fn who(&self) -> SharedString {
        match self {
            Self::Thread(thread) => correspondent(thread).into(),
            Self::Draft(draft) => match draft_people(&draft.draft) {
                people if people.is_empty() => "Draft".into(),
                people => format!("To {people}").into(),
            },
        }
    }

    fn subject(&self) -> &str {
        match self {
            Self::Thread(thread) => &thread.subject,
            Self::Draft(draft) => &draft.draft.subject,
        }
    }

    fn preview(&self) -> SharedString {
        match self {
            Self::Thread(thread) => thread.snippet.clone().into(),
            Self::Draft(draft) => draft_preview(&draft.draft).into(),
        }
    }
}

/// Each by name, or by email without one.
fn names<'a>(people: impl IntoIterator<Item = &'a Address>) -> String {
    let names = people
        .into_iter()
        .map(|a| a.name.as_deref().unwrap_or(&a.email));
    names.collect::<Vec<_>>().join(", ")
}

/// Whoever last wrote to the account in this thread. Where the account wrote every message,
/// whom its newest one is to.
fn correspondent(thread: &ThreadSummary) -> String {
    if let Some(sender) = Address::parse(&thread.sender) {
        return names([&sender]);
    }
    match names(&Address::parse_list(&thread.recipients)) {
        to if to.is_empty() => to,
        to => format!("To {to}"),
    }
}

fn draft_people(draft: &Draft) -> String {
    names(draft.to.iter().chain(&draft.cc).chain(&draft.bcc))
}

/// What the user wrote in a draft.
fn draft_preview(draft: &Draft) -> String {
    let blocks = draft.body.blocks.iter();
    let written = blocks.filter(|block| block.role == BlockRole::Written);
    let lines = written.map(Block::text).filter(|line| !line.is_empty());
    lines.collect::<Vec<_>>().join(" ")
}

#[derive(IntoElement)]
struct Row {
    item: Item,
    label: Option<SystemLabel>,
    date: SharedString,
    previews: f32,
    actions: f32,
    list: Entity<ListState>,
    menu: Entity<LabelMenu>,
}

impl RenderOnce for Row {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let Self {
            item,
            label,
            date,
            previews,
            actions,
            list,
            menu,
        } = self;
        let id = item.id();
        let name = id.name();
        let selector = match id {
            RowId::Thread(_) => format!("thread-{name}"),
            RowId::Draft(_) => name.clone(),
        };
        let actions = (actions > 0.).then(|| {
            let buttons = match &item {
                Item::Thread(thread) => thread_actions(thread, label, &menu, cx),
                Item::Draft(draft) => vec![delete_draft_button(draft.id).into_any_element()],
            };
            sliding_actions(buttons, actions)
        });
        let who = item.who();
        let subject = subject_label(item.subject());
        let dots = match &item {
            Item::Thread(thread) => label_dots(thread, &theme, cx),
            Item::Draft(_) => vec![],
        };
        let column = label_column_width(cx);
        let marks = column.map_or(DOT_WIDTH, |width| DOT_WIDTH + LABELS_GAP + width);
        let labels = column.map(|width| label_column(&name, dots, width));
        let clip = matches!(&item, Item::Thread(thread) if thread.has_attachments).then(|| {
            let selector = format!("attachment-{name}");
            icon(IconName::Paperclip, ATTACHMENT_ICON, theme.text_muted)
                .debug_selector(|| selector)
                .flex_none()
        });
        let unread = matches!(&item, Item::Thread(thread) if thread.unread);
        // An unread thread's subject is bold too, so a star can take over its dot.
        let dot = match &item {
            Item::Thread(thread) if thread.starred => Some(theme.star),
            _ => unread.then_some(theme.text),
        };
        let preview = (previews > 0.).then(|| {
            let indent = marks + DOT_GAP + WHO_WIDTH + WHO_GAP;
            preview(&name, item.preview(), indent, previews, &theme)
        });
        // The dot is in the line of the subject, so it stays beside it when a preview follows.
        let dot = div()
            .debug_selector(|| format!("dot-{name}"))
            .flex_none()
            .size(DOT_WIDTH)
            .rounded_full()
            .when_some(dot, |this, color| this.bg(color));
        let title = h_flex()
            .flex_1()
            .min_w_0()
            .gap(WHO_GAP)
            .text_sm()
            .when(unread, |text| text.font_weight(FontWeight::SEMIBOLD))
            .child(
                div()
                    .debug_selector(|| format!("who-{name}"))
                    .flex_none()
                    .w(WHO_WIDTH)
                    .truncate()
                    .child(who),
            )
            .child(div().flex_1().min_w_0().truncate().child(subject))
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .text_xs()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(theme.text_muted)
                    .children(clip)
                    .child(date),
            );
        let text = v_flex()
            .debug_selector(|| format!("text-{name}"))
            .flex_1()
            .min_w_0()
            .child(
                h_flex()
                    .gap(DOT_GAP)
                    .child(h_flex().gap(LABELS_GAP).child(dot).children(labels))
                    .child(title),
            )
            .children(preview);
        h_flex()
            .id(selector.clone())
            .debug_selector(|| selector)
            .w_full()
            .h(ROW_HEIGHT + PREVIEW_HEIGHT * previews)
            .px_3()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |style| style.bg(theme.surface))
            .on_hover(move |is_hovered, _, cx| {
                list.update(cx, |list, cx| list.hover(id, *is_hovered, cx));
            })
            .on_click(move |event, _, cx| match &item {
                Item::Thread(thread) => {
                    ThreadView::open(thread.id, &thread.subject, cx);
                    if thread.unread {
                        let (id, read) = (thread.id, ThreadAction::MarkRead);
                        let store = AppStore::global(cx);
                        store.update(cx, |store, cx| store.change_thread(id, read, cx));
                    }
                }
                // A second click can come before the first one's window.
                Item::Draft(draft) if event.click_count() == 1 => {
                    let opening = ComposeView::open_draft(draft.id, cx);
                    let store = AppStore::global(cx);
                    store.update(cx, |store, cx| store.show_failure(opening, cx));
                }
                Item::Draft(_) => {}
            })
            .child(text)
            .children(actions)
    }
}

fn preview(name: &str, text: SharedString, indent: Pixels, shown: f32, theme: &Theme) -> gpui::Div {
    // Held at the bottom, so the text slides out from under the subject as this grows.
    div()
        .relative()
        .ml(indent)
        .h(PREVIEW_HEIGHT * shown)
        .overflow_hidden()
        .opacity(shown)
        .child(
            div()
                .debug_selector(|| format!("preview-{name}"))
                .absolute()
                .bottom_0()
                .w_full()
                .truncate()
                .text_xs()
                .line_height(PREVIEW_HEIGHT)
                .text_color(theme.text_muted)
                .child(text),
        )
}

fn delete_draft_button(id: DraftId) -> Button {
    Button::new(format!("delete-draft-{}", id.get()))
        .icon(IconName::Trash)
        .variant(ButtonVariant::Destructive)
        .tooltip("Delete")
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            // Unlike a thread, it does not go to the Trash.
            let answer = window.prompt(
                PromptLevel::Warning,
                "Delete this draft?",
                Some("It can't be brought back."),
                &["Delete", "Cancel"],
                cx,
            );
            cx.spawn(async move |cx| {
                if answer.await == Ok(0) {
                    cx.update(|cx| ComposeView::delete_draft(id, cx));
                }
            })
            .detach();
        })
}

fn thread_actions(
    thread: &ThreadSummary,
    label: Option<SystemLabel>,
    menu: &Entity<LabelMenu>,
    cx: &App,
) -> Vec<AnyElement> {
    let id = thread.id;
    let button = |name: &str, tooltip: &'static str, icon: IconName| {
        Button::new(format!("{name}-{}", id.get()))
            .icon(icon)
            .variant(ButtonVariant::OnSurface)
            .tooltip(tooltip)
    };
    let change = |button: Button, action: ThreadAction| {
        button.on_click(move |event, _, cx| {
            // Or the row would open the thread too.
            cx.stop_propagation();
            // The next row is under the pointer by the second click of a double click.
            if event.click_count() == 1 {
                let store = AppStore::global(cx);
                store.update(cx, |store, cx| store.change_thread(id, action, cx));
            }
        })
    };

    let delete_or_restore = if label == Some(SystemLabel::Trash) {
        let restore = button("restore", "Restore to Inbox", IconName::TrayArrowDown);
        change(restore, ThreadAction::Restore)
    } else {
        let delete = button("delete", "Delete", IconName::Trash);
        change(
            delete.variant(ButtonVariant::Destructive),
            ThreadAction::Trash,
        )
    };
    let reply = button("reply", "Reply", IconName::ArrowBendUpLeft);
    let reply = reply.on_click(move |event, _, cx| {
        cx.stop_propagation();
        if event.click_count() == 1 {
            let opening = ComposeView::open_reply(id, None, ReplyKind::Reply, cx);
            let store = AppStore::global(cx);
            store.update(cx, |store, cx| store.show_failure(opening, cx));
        }
    });
    let archive = button("archive", "Archive", IconName::Archive);
    let star = if thread.starred {
        let star = button("star", "Remove star", IconName::StarFill);
        change(star, ThreadAction::Unstar)
    } else {
        change(button("star", "Star", IconName::Star), ThreadAction::Star)
    };
    let read = if thread.unread {
        let read = button("read", "Mark as read", IconName::EnvelopeOpen);
        change(read, ThreadAction::MarkRead)
    } else {
        let read = button("read", "Mark as unread", IconName::EnvelopeSimple);
        change(read, ThreadAction::MarkUnread)
    };
    let can_archive = label == Some(SystemLabel::Inbox) || was_found_in_inbox(thread, cx);
    let archive = can_archive.then(|| change(archive, ThreadAction::Archive));
    [Some(delete_or_restore), Some(reply), archive]
        .into_iter()
        .flatten()
        .map(IntoElement::into_any_element)
        .chain([label_button(thread, ACTION_SIZE, menu, cx)])
        .chain([star, read].map(IntoElement::into_any_element))
        .collect()
}

/// Whether a search found the thread, and it is in the inbox.
fn was_found_in_inbox(thread: &ThreadSummary, cx: &App) -> bool {
    let store = AppStore::global(cx).read(cx);
    let mut labels = store.labels().iter();
    let inbox = labels.find(|l| l.system() == Some(SystemLabel::Inbox));
    store.search_query().is_some() && inbox.is_some_and(|l| thread.labels.contains(&l.id))
}

/// The width of the column of label dots before the sender, none when the account has no labels
/// of its own.
fn label_column_width(cx: &App) -> Option<Pixels> {
    let store = AppStore::global(cx);
    let own = store
        .read(cx)
        .labels()
        .iter()
        .filter(|l| l.system().is_none());
    let slots = own.count().min(MAX_LABEL_DOTS);
    (slots > 0).then(|| LABEL_DOT * slots as f32 + LABEL_DOT_GAP * (slots - 1) as f32)
}

fn label_column(name: &str, dots: Vec<gpui::Div>, width: Pixels) -> gpui::Div {
    let selector = format!("label-dots-{name}");
    h_flex()
        .when(!dots.is_empty(), |this| this.debug_selector(|| selector))
        .flex_none()
        .w(width)
        .gap(LABEL_DOT_GAP)
        .children(dots.into_iter().take(MAX_LABEL_DOTS))
}

/// A dot in each of the thread's own labels' colors, in the sidebar's order.
fn label_dots(thread: &ThreadSummary, theme: &Theme, cx: &App) -> Vec<gpui::Div> {
    let store = AppStore::global(cx);
    let labels = store.read(cx).labels().iter();
    let own = labels.filter(|l| l.system().is_none() && thread.labels.contains(&l.id));
    own.map(|label| {
        let color = label
            .color
            .as_deref()
            .and_then(|hex| Rgba::try_from(hex).ok());
        div()
            .flex_none()
            .size(LABEL_DOT)
            .rounded_full()
            .bg(color.map_or(theme.text_muted, Into::into))
    })
    .collect()
}

fn sliding_actions(buttons: Vec<AnyElement>, shown: f32) -> gpui::Div {
    let width = ACTION_SIZE * buttons.len() as f32;
    div()
        .relative()
        .flex_none()
        .w((width + ACTIONS_GAP) * shown)
        .h(ACTION_SIZE)
        .overflow_hidden()
        .opacity(shown)
        .child(
            h_flex()
                .absolute()
                .left(ACTIONS_GAP)
                .w(width)
                .children(buttons),
        )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use futures::StreamExt as _;
    use futures::executor::block_on;
    use gpui::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point};
    use paperplane_core::test_support::{FakeMailProvider, MailCall};
    use paperplane_core::{
        AccountId, Address, AuthError, CoreError, LabelColor, MessageBody, NewMessage, RichDoc,
    };

    use super::*;
    use crate::store::{LoginState, StoreEvent, SyncProblem};
    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, start, wait_for_threads,
    };
    use crate::views::RootView;

    /// Of a row with its preview.
    const FULL_HEIGHT: Pixels = px(50.);

    #[gpui::test]
    async fn a_row_names_the_sender_before_the_subject(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx, 1).await;
        let mut thread = store.read_with(cx, |store, _| first(store));
        assert_eq!(correspondent(&thread), "Bob");
        let [dot, who, preview] =
            ["dot-1", "who-1", "preview-1"].map(|part| cx.debug_bounds(part).unwrap());
        assert_eq!(who.size.width, WHO_WIDTH);
        let labels = cx.debug_bounds("label-dots-1");
        assert!(labels.is_none(), "an unlabeled thread shows no label dots");
        // The account has one label of its own, so the column has room for one dot.
        assert_eq!(who.left(), dot.right() + LABELS_GAP + LABEL_DOT + DOT_GAP);
        assert_eq!(preview.left(), who.right() + WHO_GAP, "under the subject");
        let apart = dot.center().y - who.center().y;
        assert!(
            apart.abs() < px(1.),
            "the dot is {apart} off the line of the sender"
        );

        thread.sender = "bob@example.com".to_owned();
        assert_eq!(correspondent(&thread), "bob@example.com");
        // The account wrote every message.
        thread.sender = String::new();
        thread.recipients = "Bo <bo@example.com>, cy@example.com".to_owned();
        assert_eq!(correspondent(&thread), "To Bo, cy@example.com");
        thread.recipients = String::new();
        assert_eq!(correspondent(&thread), "");
    }

    #[gpui::test]
    async fn scrolling_near_the_end_loads_the_next_page(cx: &mut TestAppContext) {
        let messages = (0..150)
            .map(|i| inbox_message(&format!("m{i}"), &format!("t{i}"), "Hello"))
            .collect();
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        wait_for_threads(cx, &store, 100).await;
        cx.run_until_parked();

        let list = cx.debug_bounds("threads").unwrap();
        cx.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), FULL_HEIGHT * -80.)),
            ..Default::default()
        });
        wait_for_threads(cx, &store, 150).await;
    }

    #[gpui::test]
    async fn hiding_previews_slides_and_keeps_the_same_rows_in_view(cx: &mut TestAppContext) {
        let messages = (0..90)
            .map(|i| inbox_message(&format!("m{i}"), &format!("t{i}"), "Hello"))
            .collect();
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 90).await;
        cx.run_until_parked();

        let list = cx.debug_bounds("threads").unwrap();
        cx.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), FULL_HEIGHT * -30.)),
            ..Default::default()
        });
        cx.run_until_parked();
        let id = store.read_with(cx, |store, _| match store.threads_state() {
            Loadable::Ready(threads) => threads[30].id.get(),
            _ => unreachable!("the threads are loaded"),
        });
        let row: &'static str = format!("thread-{id}").leak();
        let before = cx.debug_bounds(row).unwrap();
        assert_eq!(before.size.height, FULL_HEIGHT);

        store.update(cx, |store, cx| store.set_shows_previews(false, cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let halfway = cx.debug_bounds(row).unwrap();
        assert!(halfway.size.height < FULL_HEIGHT && halfway.size.height > ROW_HEIGHT);
        assert!((halfway.top() - before.top()).abs() < px(1.));

        finish_animations(cx);
        let after = cx.debug_bounds(row).unwrap();
        assert_eq!(after.size.height, ROW_HEIGHT);
        assert!((after.top() - before.top()).abs() < px(1.));
    }

    #[gpui::test]
    async fn a_thread_with_files_shows_a_paperclip_by_its_date(cx: &mut TestAppContext) {
        let files = NewMessage {
            has_attachments: true,
            ..inbox_message("m1", "t1", "Photos")
        };
        let messages = vec![inbox_message("m0", "t0", "Hello"), files];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 2).await;
        cx.run_until_parked();
        let (with, without) = store.read_with(cx, |store, _| {
            let Loadable::Ready(threads) = store.threads_state() else {
                unreachable!("the threads are loaded")
            };
            let with = threads.iter().find(|t| t.has_attachments).unwrap().id;
            let without = threads.iter().find(|t| !t.has_attachments).unwrap().id;
            (with.get(), without.get())
        });
        let selector = |part: &str, id: i64| -> &'static str { format!("{part}-{id}").leak() };
        let clip = cx.debug_bounds(selector("attachment", with)).unwrap();
        assert!(cx.debug_bounds(selector("attachment", without)).is_none());
        let row = cx.debug_bounds(selector("thread", with)).unwrap();
        assert!(
            clip.right() > row.center().x,
            "it is at the right edge, by the date"
        );
    }

    async fn inbox(
        cx: &mut TestAppContext,
        count: usize,
    ) -> (
        Entity<AppStore>,
        Arc<FakeMailProvider>,
        &mut VisualTestContext,
    ) {
        let messages = (0..count)
            .map(|i| inbox_message(&format!("m{i}"), &format!("t{i}"), "Hello"))
            .collect();
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        wait_for_threads(cx, &store, count).await;
        cx.run_until_parked();
        (store, provider, cx)
    }

    fn point_at(cx: &mut VisualTestContext, selector: &'static str) {
        let target = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_mouse_move(target, None, Modifiers::none());
        finish_animations(cx);
    }

    fn first(store: &AppStore) -> ThreadSummary {
        match store.threads_state() {
            Loadable::Ready(threads) => threads[0].clone(),
            _ => unreachable!("the threads are loaded"),
        }
    }

    #[gpui::test]
    async fn pointing_at_a_thread_pushes_its_text_aside_for_the_actions(cx: &mut TestAppContext) {
        let (_store, _provider, cx) = inbox(cx, 3).await;
        let before = cx.debug_bounds("text-1").unwrap();
        assert!(cx.debug_bounds("archive-1").is_none());

        let row = cx.debug_bounds("thread-1").unwrap().center();
        cx.simulate_mouse_move(row, None, Modifiers::none());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let partway = cx.debug_bounds("text-1").unwrap();
        finish_animations(cx);
        let after = cx.debug_bounds("text-1").unwrap();
        assert!(before.right() > partway.right() && partway.right() > after.right());
        assert_eq!(before.left(), after.left());

        let mut left = after.right();
        for name in ["delete-1", "reply-1", "archive-1", "star-1", "read-1"] {
            let button = cx.debug_bounds(name).expect(name);
            assert!(button.left() >= left && button.right() <= before.right());
            left = button.right();
        }

        point_at(cx, "thread-2");
        assert!(cx.debug_bounds("archive-1").is_none());
        assert_eq!(cx.debug_bounds("text-1").unwrap(), before);
        assert!(cx.debug_bounds("archive-2").is_some());
    }

    #[gpui::test]
    async fn the_actions_stay_away_while_the_list_scrolls(cx: &mut TestAppContext) {
        let (_store, _provider, cx) = inbox(cx, 90).await;
        point_at(cx, "thread-2");
        assert!(cx.debug_bounds("star-2").is_some());

        let position = cx.debug_bounds("thread-2").unwrap().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            ..Default::default()
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("star-3").is_none());

        finish_animations(cx);
        finish_animations(cx);
        assert!(cx.debug_bounds("star-2").is_none());
        assert!(cx.debug_bounds("star-3").is_some());
    }

    #[gpui::test]
    async fn the_reply_button_opens_a_reply_or_says_why_not(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 1).await;
        let mut events = cx.events(&store);
        point_at(cx, "thread-1");
        click(cx, "reply-1");
        let gone = CoreError::NotFound("message").user_message().to_owned();
        while events.next().await != Some(StoreEvent::Error(gone.clone())) {}

        provider.set_body("m0", MessageBody::default());
        click(cx, "reply-1");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.background_executor.run_until_parked();
            let windows = cx.cx.update(|cx| cx.windows());
            if windows
                .iter()
                .any(|w| w.downcast::<ComposeView>().is_some())
            {
                break;
            }
            assert!(Instant::now() < deadline, "no reply opened");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    async fn saved_drafts_are_in_drafts_and_can_be_opened_and_deleted(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let draft = Draft {
            to: Address::parse_list("Bo <bo@example.com>"),
            body: RichDoc::from_plain_text("Noon?\n\nAda"),
            ..Draft::new(AccountId::new(1))
        };
        assert_eq!(draft_people(&draft), "Bo");
        assert_eq!(draft_preview(&draft), "Noon? Ada");
        block_on(core.compose().save_draft(None, draft.clone())).unwrap();
        let store = start(cx, core.clone());
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();
        assert!(cx.debug_bounds("draft-1").is_none(), "only in Drafts");

        cx.simulate_keystrokes("secondary-4");
        wait_for_threads(cx, &store, 0).await;
        // One saved later shows up by itself.
        block_on(core.compose().save_draft(None, draft)).unwrap();
        cx.condition(&store, |store, _| store.listed_drafts().len() == 2)
            .await;
        cx.run_until_parked();
        let (first, second) = ("draft-2", "draft-1");
        let top = |cx: &mut VisualTestContext, row| cx.debug_bounds(row).unwrap().top();
        assert!(top(cx, first) < top(cx, second));

        click(cx, first);
        let deadline = Instant::now() + Duration::from_secs(5);
        while cx.cx.update(|cx| cx.windows()).len() < 2 {
            assert!(Instant::now() < deadline, "the draft never opened");
            cx.background_executor.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }

        point_at(cx, second);
        click(cx, "delete-draft-1");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        click(cx, "delete-draft-1");
        cx.simulate_prompt_answer("Delete");
        cx.condition(&store, |store, _| store.listed_drafts().len() == 1)
            .await;
    }

    #[gpui::test]
    async fn opening_an_unread_thread_marks_it_as_read(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 1).await;
        point_at(cx, "thread-1");
        click(cx, "read-1");
        cx.condition(&store, |store, _| !store.is_changing()).await;
        store.read_with(cx, |store, _| assert!(first(store).unread));
        provider.take_calls();
        let read_calls = |provider: &FakeMailProvider| {
            let calls = provider.take_calls().into_iter();
            let read =
                |call: &MailCall| matches!(call, MailCall::Change(_, _, ThreadAction::MarkRead));
            calls.filter(read).count()
        };

        click(cx, "text-1");
        store.read_with(cx, |store, _| assert!(!first(store).unread));
        cx.condition(&store, |store, _| !store.is_changing()).await;
        assert_eq!(cx.update(|_, cx| cx.windows().len()), 2, "and it opened");
        assert_eq!(read_calls(&provider), 1);

        // Already read: opening it again tells Gmail nothing.
        click(cx, "text-1");
        cx.condition(&store, |store, _| !store.is_changing()).await;
        assert_eq!(read_calls(&provider), 0);
    }

    #[gpui::test]
    async fn the_buttons_change_the_thread_without_opening_it(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 2).await;
        point_at(cx, "thread-1");
        provider.take_calls();

        click(cx, "star-1");
        store.read_with(cx, |store, _| assert!(first(store).starred));
        cx.condition(&store, |store, _| !store.is_changing()).await;
        click(cx, "read-1");
        store.read_with(cx, |store, _| assert!(first(store).unread));
        cx.condition(&store, |store, _| !store.is_changing()).await;
        click(cx, "delete-1");
        wait_for_threads(cx, &store, 1).await;
        cx.condition(&store, |store, _| !store.is_changing()).await;
        assert_eq!(cx.update(|_, cx| cx.windows().len()), 1);

        let changes: Vec<_> = provider
            .take_calls()
            .into_iter()
            .filter_map(|call| match call {
                MailCall::Change(thread, _, action) => Some((thread, action)),
                _ => None,
            })
            .collect();
        let expected = [
            ThreadAction::Star,
            ThreadAction::MarkUnread,
            ThreadAction::Trash,
        ];
        assert_eq!(changes, expected.map(|action| ("t1".to_owned(), action)));
    }

    #[gpui::test]
    async fn pointing_at_the_label_button_opens_a_menu_that_labels_the_thread(
        cx: &mut TestAppContext,
    ) {
        let (store, provider, cx) = inbox(cx, 2).await;
        point_at(cx, "thread-1");
        assert!(cx.debug_bounds("label-menu").is_none());
        point_at(cx, "labels-1");
        assert!(cx.debug_bounds("label-entry-Label_7").is_some());
        let button = cx.debug_bounds("labels-1").unwrap();
        let menu = cx.debug_bounds("label-menu").unwrap();
        assert_eq!(
            menu.top() - button.bottom(),
            px(4.),
            "just below the button"
        );
        assert_eq!(menu.right(), button.right());
        provider.take_calls();

        click(cx, "label-entry-Label_7");
        let receipts = store.read_with(cx, |store, _| {
            let found = store.labels().iter().find(|l| l.remote_id == "Label_7");
            found.unwrap().id
        });
        store.read_with(cx, |store, _| {
            assert!(first(store).labels.contains(&receipts))
        });
        assert!(
            cx.debug_bounds("label-menu").is_some(),
            "it stays open for another"
        );
        let [dots, dot, who] =
            ["label-dots-1", "dot-1", "who-1"].map(|part| cx.debug_bounds(part).unwrap());
        assert!(
            dot.right() < dots.left() && dots.right() < who.left(),
            "the row shows its label beside its dot, before the sender"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut calls = vec![];
        while calls.is_empty() {
            assert!(
                Instant::now() < deadline,
                "the label never reached the provider"
            );
            cx.run_until_parked();
            let taken = provider.take_calls().into_iter();
            calls.extend(taken.filter(|call| matches!(call, MailCall::Label(..))));
            std::thread::sleep(Duration::from_millis(5));
        }
        let label = MailCall::Label("t1".to_owned(), "Label_7".to_owned(), true);
        assert_eq!(calls, [label]);

        // Leaving both the button and the menu closes it, once the pointer has had time to
        // cross between them.
        point_at(cx, "label-INBOX");
        assert!(cx.debug_bounds("label-menu").is_none());
        assert!(cx.debug_bounds("labels-1").is_none());
    }

    #[gpui::test]
    async fn a_new_labels_color_is_picked_from_a_strip_beside_its_name(cx: &mut TestAppContext) {
        let (_store, provider, cx) = inbox(cx, 1).await;
        point_at(cx, "thread-1");
        point_at(cx, "labels-1");
        click(cx, "new-label-entry");
        let swatch = cx.debug_bounds("new-label-color").unwrap();
        let form = cx.debug_bounds("new-label").unwrap();
        assert_eq!(
            swatch.right(),
            form.right(),
            "the color is right of the name"
        );
        assert!(cx.debug_bounds("label-colors").is_none());

        point_at(cx, "new-label-color");
        let strip = cx
            .debug_bounds("label-colors")
            .expect("pointing opens the strip");
        assert!(strip.top() > swatch.bottom() && strip.top() < swatch.bottom() + px(8.));
        assert_eq!(strip.right(), swatch.right());

        click(cx, "label-color-3");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("label-colors").is_none(),
            "a pick closes it"
        );
        assert!(cx.debug_bounds("label-menu").is_some(), "but not the menu");
        provider.take_calls();
        cx.simulate_input("Trips");
        cx.simulate_keystrokes("enter");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(Instant::now() < deadline, "the label was never made");
            cx.run_until_parked();
            let calls = provider.take_calls();
            if let Some(MailCall::CreateLabel(name, color)) = calls
                .into_iter()
                .find(|call| matches!(call, MailCall::CreateLabel(..)))
            {
                assert_eq!(name, "Trips");
                assert_eq!(color, Some(LabelColor::PALETTE[3]));
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    async fn a_label_made_from_the_menu_goes_on_the_thread(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 2).await;
        point_at(cx, "thread-1");
        point_at(cx, "labels-1");
        click(cx, "new-label-entry");
        assert!(cx.debug_bounds("new-label").is_some());
        // Typing takes a while, and the pointer may wander off meanwhile.
        point_at(cx, "label-INBOX");
        assert!(
            cx.debug_bounds("new-label").is_some(),
            "what was typed is kept"
        );
        provider.take_calls();
        cx.simulate_input("Trips");
        cx.simulate_keystrokes("enter");

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut calls = vec![];
        while calls.len() < 2 {
            assert!(
                Instant::now() < deadline,
                "the label was never made and used"
            );
            cx.run_until_parked();
            let taken = provider.take_calls().into_iter();
            calls
                .extend(taken.filter(|call| {
                    matches!(call, MailCall::CreateLabel(..) | MailCall::Label(..))
                }));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(&calls[0], MailCall::CreateLabel(name, Some(_)) if name == "Trips"));
        let label = MailCall::Label("t1".to_owned(), "Label_Trips".to_owned(), true);
        assert_eq!(calls[1], label);
        assert!(cx.debug_bounds("label-menu").is_none());
        cx.condition(&store, |store, _| {
            store.labels().iter().any(|l| l.remote_id == "Label_Trips")
        })
        .await;
    }

    #[gpui::test]
    async fn a_thread_in_the_trash_can_be_restored_to_the_inbox(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 2).await;
        point_at(cx, "thread-1");
        assert!(cx.debug_bounds("restore-1").is_none());
        click(cx, "delete-1");
        wait_for_threads(cx, &store, 1).await;
        cx.condition(&store, |store, _| !store.is_changing()).await;

        let show = |cx: &mut VisualTestContext, label| {
            store.update(cx, |store, cx| {
                let found = store.labels().iter().find(|l| l.system() == Some(label));
                let id = found.unwrap().id;
                store.select_label(id, cx);
            });
        };
        show(cx, SystemLabel::Trash);
        wait_for_threads(cx, &store, 1).await;
        point_at(cx, "thread-1");
        assert!(cx.debug_bounds("delete-1").is_none());
        provider.take_calls();
        click(cx, "restore-1");
        wait_for_threads(cx, &store, 0).await;
        cx.condition(&store, |store, _| !store.is_changing()).await;
        let restore = MailCall::Change("t1".into(), "m1".into(), ThreadAction::Restore);
        assert!(provider.take_calls().contains(&restore));

        show(cx, SystemLabel::Inbox);
        wait_for_threads(cx, &store, 2).await;
    }

    #[gpui::test]
    async fn a_refused_change_is_taken_back_and_explained(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx, 2).await;
        provider.expect_change(Err(AuthError::MissingScope.into()));
        point_at(cx, "thread-1");
        click(cx, "archive-1");
        cx.condition(&store, |store, _| {
            matches!(&store.sync_problems()[..], [(_, SyncProblem::ReadOnly)])
        })
        .await;
        wait_for_threads(cx, &store, 2).await;

        click(cx, "sync-warning");
        click(cx, "fix-sign-in-1");
        store.read_with(cx, |store, _| {
            assert_ne!(store.login_state(), &LoginState::Idle, "a sign-in started");
        });
    }
}
