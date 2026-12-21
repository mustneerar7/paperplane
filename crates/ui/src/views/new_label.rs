//! The small form that makes a label, or changes one: a name and one of Gmail's colors. The
//! sidebar shows it under its Labels heading, or in place of the label it changes, and the Label
//! menu of a thread inside itself. The color sits beside
//! the name; pointing at it opens a strip of the others to pick from.

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, AppContext, Bounds, Context, Entity, EventEmitter,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Render, Rgba,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window, anchored,
    deferred, div, point, px, size,
};
use paperplane_core::{Label, LabelColor, LabelId};

use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, IconName, TextInput, TextInputEvent, icon,
};
use crate::views::layout::{h_flex, v_flex};

const SWATCH: Pixels = px(18.);
const STRIP_SWATCH: Pixels = px(16.);
const STRIP_GAP: Pixels = px(4.);
/// How long the strip waits once the pointer leaves the color or the strip, so it can cross the
/// gap between them.
const GRACE: Duration = Duration::from_millis(150);

pub(crate) enum NewLabelEvent {
    Saved(Label),
    Cancelled,
}

pub(crate) struct NewLabelForm {
    /// The label being changed, or none for a new one.
    editing: Option<LabelId>,
    name: Entity<TextInput>,
    color: LabelColor,
    error: Option<SharedString>,
    saving: Option<Task<()>>,
    picking: bool,
    on_swatch: bool,
    on_strip: bool,
    closing: Option<Task<()>>,
    _subscription: Subscription,
}

impl EventEmitter<NewLabelEvent> for NewLabelForm {}

impl NewLabelForm {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Label name")
                .quiet_placeholder()
        });
        let subscription = cx.subscribe(&name, |this, _, event, cx| match event {
            TextInputEvent::Submitted => this.create(cx),
            TextInputEvent::Changed => {
                this.error = None;
                cx.notify();
            }
            TextInputEvent::Blurred => {}
        });
        Self {
            editing: None,
            name,
            color: unused_color(cx),
            error: None,
            saving: None,
            picking: false,
            on_swatch: false,
            on_strip: false,
            closing: None,
            _subscription: subscription,
        }
    }

    /// Whether the strip of colors is open, which lies outside the form.
    pub(crate) fn is_picking(&self) -> bool {
        self.picking
    }

    fn hover(&mut self, on_strip: bool, hovered: bool, cx: &mut Context<Self>) {
        if on_strip {
            self.on_strip = hovered;
        } else {
            self.on_swatch = hovered;
        }
        if hovered {
            self.picking = true;
            self.closing = None;
            cx.notify();
        } else if self.picking {
            self.closing = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(GRACE).await;
                let _ = this.update(cx, |this, cx| {
                    if !this.on_swatch && !this.on_strip {
                        this.stop_picking(cx);
                    }
                });
            }));
        }
    }

    fn pick(&mut self, color: LabelColor, cx: &mut Context<Self>) {
        self.color = color;
        self.stop_picking(cx);
    }

    fn stop_picking(&mut self, cx: &mut Context<Self>) {
        self.picking = false;
        self.on_strip = false;
        self.closing = None;
        cx.notify();
    }

    /// The form for changing `label`, filled in with its name and color.
    pub(crate) fn editing(label: &Label, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut form = Self::new(window, cx);
        form.editing = Some(label.id);
        let color = label.color.as_deref();
        let known = LabelColor::PALETTE
            .into_iter()
            .find(|c| color.is_some_and(|color| c.background.eq_ignore_ascii_case(color)));
        if let Some(known) = known {
            form.color = known;
        }
        let name = label.name.clone();
        form.name
            .update(cx, |input, cx| input.set_text(name, window, cx));
        form.error = None;
        form
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.name.focus_handle(cx), cx);
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().trim().to_owned();
        if name.is_empty() || self.saving.is_some() {
            return;
        }
        let store = AppStore::global(cx).read(cx);
        let made = match self.editing {
            Some(label) => store.update_label(label, name, Some(self.color)),
            None => store.create_label(name, Some(self.color)),
        };
        let Some(made) = made else {
            return;
        };
        self.saving = Some(cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = None;
                match made {
                    Ok(label) => cx.emit(NewLabelEvent::Saved(label)),
                    Err(error) => this.error = Some(error.user_message().into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

// The first color no label has yet, so a new one stands out from the rest.
fn unused_color(cx: &Context<NewLabelForm>) -> LabelColor {
    let labels = AppStore::global(cx).read(cx).labels();
    let used = |color: &LabelColor| {
        let used = labels.iter().filter_map(|l| l.color.as_deref());
        used.into_iter()
            .any(|c| c.eq_ignore_ascii_case(color.background))
    };
    let palette = LabelColor::PALETTE;
    palette.into_iter().find(|c| !used(c)).unwrap_or(palette[0])
}

fn rgba(hex: &str) -> Rgba {
    Rgba::try_from(hex).unwrap_or_default()
}

impl NewLabelForm {
    // Below the color, lined up with its right edge, over whatever is there.
    fn strip(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let swatches = LabelColor::PALETTE
            .into_iter()
            .enumerate()
            .map(|(i, color)| {
                let picked = color == self.color;
                div()
                    .id(("label-color", i))
                    .debug_selector(move || format!("label-color-{i}"))
                    .flex_none()
                    .size(STRIP_SWATCH)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(color.background))
                    .cursor_pointer()
                    .when(picked, |this| {
                        this.child(icon(IconName::Check, px(10.), rgba(color.text).into()))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick(color, cx);
                        this.focus(window, cx);
                    }))
            });
        let strip = h_flex()
            .id("label-colors")
            .debug_selector(|| "label-colors".to_owned())
            .gap_1p5()
            .p_1p5()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_lg()
            .occlude()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.hover(true, *hovered, cx)))
            .children(swatches);
        let target = Bounds::new(point(px(0.), px(0.)), size(SWATCH, SWATCH));
        // Pinned to the color's top left, as the Label menu is to its button.
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .position_mode(AnchoredPositionMode::Local)
                    .attach(target, Anchor::BottomRight)
                    .offset(point(px(0.), STRIP_GAP))
                    .child(strip),
            ))
            .into_any_element()
    }
}

impl Render for NewLabelForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let empty = self.name.read(cx).text().trim().is_empty();
        let saving = self.saving.is_some();
        let swatch = div()
            .id("new-label-color")
            .debug_selector(|| "new-label-color".to_owned())
            .relative()
            .flex_none()
            .size(SWATCH)
            .rounded_full()
            .bg(rgba(self.color.background))
            .cursor_pointer()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.hover(false, *hovered, cx)))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.picking {
                    this.stop_picking(cx);
                } else {
                    this.picking = true;
                    cx.notify();
                }
            }))
            .when(self.picking, |this| this.child(self.strip(&theme, cx)));
        let cancel = Button::new("new-label-cancel")
            .label("Cancel")
            .size(ButtonSize::Small)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(NewLabelEvent::Cancelled)));
        let create = Button::new("new-label-create")
            .label(match (self.editing.is_some(), saving) {
                (true, true) => "Saving…",
                (true, false) => "Save",
                (false, true) => "Creating…",
                (false, false) => "Create",
            })
            .size(ButtonSize::Small)
            .variant(ButtonVariant::Primary)
            .disabled(empty || saving)
            .on_click(cx.listener(|this, _, _, cx| this.create(cx)));
        v_flex()
            .debug_selector(|| "new-label".to_owned())
            .gap_2()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(NewLabelEvent::Cancelled);
                }
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(28.))
                            .px_2()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .text_size(px(13.))
                            .text_color(theme.text)
                            .child(self.name.clone()),
                    )
                    .child(swatch),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .debug_selector(|| "new-label-error".to_owned())
                    .text_size(px(11.))
                    .text_color(theme.danger)
                    .child(error)
            }))
            .child(h_flex().justify_end().gap_1().child(cancel).child(create))
    }
}
