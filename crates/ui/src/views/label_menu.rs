//! The Label button among a thread's actions in the list, and the menu of the account's own
//! labels that opens while the pointer is on it. Each entry shows the label's color and a tick
//! when the thread has it; a click puts it on or takes it off and leaves the menu open, so
//! several can be picked in a row.

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, App, Bounds, Context, Entity, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, Task, anchored, deferred, div, point, px, size,
};
use paperplane_core::{Label, LabelId, ThreadId, ThreadSummary};

use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, IconName, icon};
use crate::views::label_look;
use crate::views::layout::{h_flex, v_flex};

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
                    if !this.on_button && !this.on_menu {
                        this.close(cx);
                    }
                });
            }));
        }
    }
}

/// The button, with the menu below it when open. None when the account has no labels of its
/// own.
pub(crate) fn label_button(
    thread: &ThreadSummary,
    size_: Pixels,
    menu: &Entity<LabelMenu>,
    cx: &App,
) -> Option<AnyElement> {
    let own: Vec<Label> = AppStore::global(cx)
        .read(cx)
        .labels()
        .iter()
        .filter(|l| l.system().is_none())
        .cloned()
        .collect();
    if own.is_empty() {
        return None;
    }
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
    Some(
        div()
            .id(format!("labels-trigger-{}", id.get()))
            .relative()
            .flex_none()
            .on_hover(move |is_hovered, _, cx| {
                hovered.update(cx, |menu, cx| menu.hover(id, false, *is_hovered, cx));
            })
            .child(button)
            .children(list)
            .into_any_element(),
    )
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
        .on_mouse_down_out(move |_, _, cx| left.update(cx, |menu, cx| menu.close(cx)))
        .child(
            div()
                .px_2()
                .pt_1()
                .pb_1p5()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child("Label as"),
        )
        .children(entries);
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
