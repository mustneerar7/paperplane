use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, Bounds, Context, Div, FocusHandle, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, Window, anchored,
    deferred, div, point, px, relative, size,
};

use crate::theme::Theme;
use crate::views::components::{IconName, icon};
use crate::views::layout::{h_flex, v_flex};

type Part = Box<dyn Fn(&mut Context<Dropdown>) -> AnyElement>;

#[derive(Debug, Clone, Copy)]
enum Place {
    Above,
    BelowLeft,
    BelowRight,
    BelowAppBar,
    InRow(Pixels),
}

/// Something to click, with a menu that opens next to it: below, unless told otherwise.
pub(crate) struct Dropdown {
    id: SharedString,
    trigger: Part,
    /// Without one, the menu is as wide as what it holds, and no narrower than what is clicked.
    width: Option<Pixels>,
    content: Part,
    place: Place,
    fills: bool,
    open: bool,
    focus_handle: FocusHandle,
    /// What had focus when the menu opened, which gets it back.
    focused_before: Option<FocusHandle>,
    _blur: Subscription,
}

impl Dropdown {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        trigger: impl Fn(&mut Context<Self>) -> AnyElement + 'static,
        width: impl Into<Option<Pixels>>,
        content: impl Fn(&mut Context<Self>) -> AnyElement + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let blur = cx.on_blur(&focus_handle, window, Self::close);
        Self {
            id: id.into(),
            trigger: Box::new(trigger),
            width: width.into(),
            content: Box::new(content),
            place: Place::BelowAppBar,
            fills: false,
            open: false,
            focus_handle,
            focused_before: None,
            _blur: blur,
        }
    }

    /// For the bottom left of the window: the menu opens upwards, towards the right.
    pub(crate) fn above(mut self) -> Self {
        self.place = Place::Above;
        self
    }

    /// What is clicked takes all the width its row has left, instead of only what it needs.
    pub(crate) fn fill(mut self) -> Self {
        self.fills = true;
        self
    }

    /// For a field in a form: the menu opens just below it, towards the right.
    pub(crate) fn below_left(mut self) -> Self {
        self.place = Place::BelowLeft;
        self
    }

    /// For the right end of a row: the menu opens just below it, towards the left.
    pub(crate) fn below_right(mut self) -> Self {
        self.place = Place::BelowRight;
        self
    }

    /// For a square button of this size in a row that is itself clickable and shows the button
    /// while the pointer is on it. The menu opens below, or above where the window ends.
    pub(crate) fn in_row(mut self, button: Pixels) -> Self {
        self.place = Place::InRow(button);
        self
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.focused_before = window.focused(cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        let before = self.focused_before.take();
        if let Some(before) = before.filter(|_| self.focus_handle.is_focused(window)) {
            before.focus(window, cx);
        }
        cx.notify();
    }

    fn menu(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let selector = format!("{}-menu", self.id);
        let menu = v_flex()
            .map(|this| match self.place {
                Place::InRow(_) => this,
                _ => this.absolute(),
            })
            .map(|this| match self.place {
                Place::InRow(_) => this,
                // Just above what was clicked, however tall that is.
                Place::Above => this.bottom(relative(1.)).mb_2().left_0(),
                Place::BelowAppBar => this.top(px(44.)).right_0(),
                Place::BelowRight => this.top(px(30.)).right_0(),
                Place::BelowLeft => this.top(px(30.)).left_0(),
            })
            .map(|this| match self.width {
                Some(width) => this.w(width),
                None => this.min_w(relative(1.)),
            })
            .track_focus(&self.focus_handle)
            .debug_selector(|| selector)
            // The menu lies over the page.
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }))
            .rounded(px(10.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_lg()
            .child((self.content)(cx));
        let Place::InRow(button) = self.place else {
            return deferred(menu).into_any_element();
        };
        let target = Bounds::new(point(px(0.), px(0.)), size(button, button));
        // Pinned to the button's top left, which the target is measured from.
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .position_mode(AnchoredPositionMode::Local)
                    .attach(target, Anchor::BottomRight)
                    .offset(point(px(0.), px(4.)))
                    .child(menu),
            ))
            .into_any_element()
    }
}

/// What to click for a menu that picks one of several: the current choice.
pub(crate) fn choice(
    selector: impl Into<String>,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    let hover = theme.surface_hover;
    h_flex()
        .debug_selector(|| selector.into())
        .h(px(24.))
        .px_2()
        .gap_1()
        .rounded(px(6.))
        .hover(move |style| style.bg(hover))
        .child(div().min_w_0().truncate().child(label.into()))
        .child(icon(IconName::CaretDown, px(12.), theme.text_muted))
}

/// One choice in a menu. Act on a click, not on the mouse going down: that would close the menu
/// before it takes the focus, which then would not go back to where it was.
pub(crate) fn menu_entry(
    selector: impl Into<String>,
    label: impl Into<SharedString>,
    selected: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let hover = theme.surface_hover;
    let selector = selector.into();
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(|| selector)
        .px_2()
        .py_1()
        .rounded(px(6.))
        .truncate()
        .when(selected, |this| this.bg(theme.surface))
        .hover(move |style| style.bg(hover))
        .child(label.into())
}

/// An entry with a slot before its name, for a tick or an icon. Sized like the sidebar's. The
/// pointed-at one lights up, unless it has a color of its own. Act on a click, as in `menu_entry`.
pub(crate) fn marked_entry(
    id: impl Into<SharedString>,
    mark: Option<IconName>,
    name: impl Into<SharedString>,
    color: Hsla,
    theme: &Theme,
) -> Stateful<Div> {
    const MARK: Pixels = px(16.);
    let id: SharedString = id.into();
    let selector = id.to_string();
    let hover = theme.surface;
    let lit = if color == theme.text_muted {
        theme.text
    } else {
        color
    };
    let mark = mark.map(|mark| {
        icon(mark, MARK, color).group_hover(id.clone(), move |style| style.text_color(lit))
    });
    h_flex()
        .id(id.clone())
        .group(id)
        .debug_selector(|| selector)
        .gap_2()
        .px_2p5()
        .py_1()
        .rounded(px(6.))
        .text_size(px(13.))
        .hover(move |style| style.bg(hover).text_color(lit))
        .child(div().flex_none().size(MARK).children(mark))
        .text_color(color)
        .child(div().flex_1().child(name.into()))
}

impl Render for Dropdown {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let trigger = div()
            .id(self.id.clone())
            .child((self.trigger)(cx))
            // A click while the menu is open lands outside it, which closes it.
            .when(!self.open, |this| {
                this.on_click(cx.listener(|this, _, window, cx| this.open(window, cx)))
            });
        div()
            .relative()
            .map(|this| match self.fills {
                true => this.flex_1().min_w_0(),
                false => this.flex_none(),
            })
            .map(|this| match self.place {
                // Neither a press here nor its click is one on the row. Hiding the row from the
                // pointer would do that too, but the row would take the button away again.
                Place::InRow(_) => {
                    this.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                }
                // Pressing it in the app bar must not drag the window.
                _ => this.occlude(),
            })
            .child(trigger)
            .when(self.open, |this| this.child(self.menu(&theme, cx)))
    }
}
