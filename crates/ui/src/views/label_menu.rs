//! The Label button among a thread's actions in the list, and the menu of the account's own
//! labels that opens while the pointer is on it. Each entry shows the label's color and a tick
//! when the thread has it; a click puts it on or takes it off and leaves the menu open, so
//! several can be picked in a row. Its last entry opens a form for a new label, which goes on
//! the thread once made.

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, App, AppContext, Bounds, Context, Entity,
    InteractiveElement, IntoElement, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, anchored, deferred, div, point,
    px, size,
};
use paperplane_core::{Label, LabelId, ThreadId, ThreadSummary};

use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, IconName, icon};
use crate::views::label_look;
use crate::views::layout::{h_flex, v_flex};
use crate::views::new_label::{NewLabelEvent, NewLabelForm};

/// How long the menu waits once the pointer leaves the button or the menu, so it can cross the
/// gap between them.
const GRACE: Duration = Duration::from_millis(150);
const MENU_WIDTH: Pixels = px(220.);
const MENU_GAP: Pixels = px(2.);

/// Which thread's menu is open, kept by the list so it outlives each row.
#[derive(Default)]
pub(crate) struct LabelMenu {
    open: Option<ThreadId>,
    on_button: bool,
    on_menu: bool,
    closing: Option<Task<()>>,
    /// The form for a new label. While it is open, the pointer leaving does not close the menu,
    /// which would throw away what was typed.
    form: Option<(Entity<NewLabelForm>, Subscription)>,
}

impl LabelMenu {
    pub(crate) fn open_for(&self) -> Option<ThreadId> {
        self.open
    }

    fn open(&mut self, thread: ThreadId, cx: &mut Context<Self>) {
        self.open = Some(thread);
        self.closing = None;
        cx.notify();
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.is_none() {
            return;
        }
        *self = Self::default();
        cx.notify();
    }

    fn hover(&mut self, thread: ThreadId, on_menu: bool, hovered: bool, cx: &mut Context<Self>) {
        if on_menu {
            self.on_menu = hovered;
        } else {
            self.on_button = hovered;
        }
        if hovered {
            self.open(thread, cx);
        } else if self.open == Some(thread) {
            self.closing = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(GRACE).await;
                let _ = this.update(cx, |this, cx| {
                    if !this.on_button && !this.on_menu && this.form.is_none() {
                        this.close(cx);
                    }
                });
            }));
        }
    }

    fn start_new(&mut self, thread: ThreadId, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| NewLabelForm::new(window, cx));
        let done = cx.subscribe(
            &form,
            move |this, _, event: &NewLabelEvent, cx| match event {
                NewLabelEvent::Created(label) => {
                    let label = label.id;
                    AppStore::global(cx).update(cx, |store, cx| {
                        store.label_thread(thread, label, true, cx);
                    });
                    this.close(cx);
                }
                NewLabelEvent::Cancelled => {
                    this.form = None;
                    if !this.on_button && !this.on_menu {
                        this.close(cx);
                    }
                    cx.notify();
                }
            },
        );
        form.update(cx, |form, cx| form.focus(window, cx));
        self.form = Some((form, done));
        cx.notify();
    }
}

/// The button, with the menu below it when open.
pub(crate) fn label_button(
    thread: &ThreadSummary,
    size_: Pixels,
    menu: &Entity<LabelMenu>,
    cx: &App,
) -> AnyElement {
    let own: Vec<Label> = AppStore::global(cx)
        .read(cx)
        .labels()
        .iter()
        .filter(|l| l.system().is_none())
        .cloned()
        .collect();
    let id = thread.id;
    let open = menu.read(cx).open_for() == Some(id);
    let clicked = menu.clone();
    let button = Button::new(format!("labels-{}", id.get()))
        .icon(IconName::Tag)
        .variant(ButtonVariant::OnSurface)
        .on_click(move |event, _, cx| {
            // Or the row would open the thread too.
            cx.stop_propagation();
            if event.click_count() == 1 {
                clicked.update(cx, |menu, cx| menu.open(id, cx));
            }
        });
    let hovered = menu.clone();
    let list = open.then(|| label_list(id, &thread.labels, own, size_, menu, cx));
    div()
        .id(format!("labels-trigger-{}", id.get()))
        .relative()
        .flex_none()
        .on_hover(move |is_hovered, _, cx| {
            hovered.update(cx, |menu, cx| menu.hover(id, false, *is_hovered, cx));
        })
        .child(button)
        .children(list)
        .into_any_element()
}

// Below the button, lined up with its right edge, or above it where the window ends.
fn label_list(
    thread: ThreadId,
    has: &[LabelId],
    own: Vec<Label>,
    button: Pixels,
    menu: &Entity<LabelMenu>,
    cx: &App,
) -> AnyElement {
    let theme = *Theme::get(cx);
    let entries = own.into_iter().map(|label| {
        let on = has.contains(&label.id);
        entry(thread, &label, on, &theme)
    });
    let form = menu.read(cx).form.as_ref().map(|(form, _)| form.clone());
    let new = match form {
        Some(form) => div().p_2().child(form).into_any_element(),
        None => new_entry(thread, menu, &theme).into_any_element(),
    };
    let (hovered, left) = (menu.clone(), menu.clone());
    let list = v_flex()
        .id("label-menu")
        .debug_selector(|| "label-menu".to_owned())
        .w(MENU_WIDTH)
        .max_h(px(320.))
        .overflow_y_scroll()
        .p_1()
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .shadow_lg()
        // The menu lies over the rows below.
        .occlude()
        .on_hover(move |is_hovered, _, cx| {
            hovered.update(cx, |menu, cx| menu.hover(thread, true, *is_hovered, cx));
        })
        .on_mouse_down_out(move |_, _, cx| {
            left.update(cx, |menu, cx| {
                // The form's colors lie outside the menu.
                let picking = menu
                    .form
                    .as_ref()
                    .is_some_and(|(f, _)| f.read(cx).is_picking());
                if !picking {
                    menu.close(cx);
                }
            });
        })
        .children(entries)
        .child(div().my_1().h(px(1.)).bg(theme.divider))
        .child(new);
    let target = Bounds::new(point(px(0.), px(0.)), size(button, button));
    // Pinned to the button's top left, so the target is measured from there and not from
    // below the button, where it would otherwise be laid out.
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .position_mode(AnchoredPositionMode::Local)
                .attach(target, Anchor::BottomRight)
                .offset(point(px(0.), MENU_GAP))
                .child(list),
        ))
        .into_any_element()
}

fn new_entry(thread: ThreadId, menu: &Entity<LabelMenu>, theme: &Theme) -> impl IntoElement {
    let menu = menu.clone();
    let hover = theme.surface;
    h_flex()
        .id("new-label-entry")
        .debug_selector(|| "new-label-entry".to_owned())
        .h(px(28.))
        .px_2()
        .gap_2()
        .rounded(px(6.))
        .text_size(px(13.))
        .text_color(theme.text)
        .hover(move |style| style.bg(hover))
        .child(icon(IconName::Plus, px(14.), theme.text_muted))
        .child("New label…")
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            menu.update(cx, |menu, cx| menu.start_new(thread, window, cx));
        })
}

fn entry(thread: ThreadId, label: &Label, on: bool, theme: &Theme) -> impl IntoElement + use<> {
    let id = label.id;
    let look = label_look(label);
    let selector = format!("label-entry-{}", label.remote_id);
    let hover = theme.surface;
    h_flex()
        .id(SharedString::from(selector.clone()))
        .debug_selector(|| selector)
        .h(px(28.))
        .px_2()
        .gap_2()
        .rounded(px(6.))
        .text_size(px(13.))
        .text_color(theme.text)
        .hover(move |style| style.bg(hover))
        .child(look.icon.render(px(14.), theme.text_muted))
        .child(div().flex_1().min_w_0().truncate().child(look.name))
        .child(div().flex_none().size(px(14.)).when(on, |this| {
            this.child(icon(IconName::Check, px(14.), theme.text))
        }))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            AppStore::global(cx).update(cx, |store, cx| store.label_thread(thread, id, !on, cx));
        })
}
