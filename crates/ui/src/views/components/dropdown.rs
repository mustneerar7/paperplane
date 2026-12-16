use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, Render, SharedString, Styled, Subscription, Window, deferred, div, px,
};

use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, IconName};
use crate::views::layout::v_flex;

type Content = Box<dyn Fn(&mut Context<Dropdown>) -> AnyElement>;

/// An icon button for the app bar, with a menu that drops from it.
pub(crate) struct Dropdown {
    id: SharedString,
    icon: IconName,
    variant: ButtonVariant,
    width: Pixels,
    content: Content,
    open: bool,
    focus_handle: FocusHandle,
    /// What had focus when the menu opened, which gets it back.
    focused_before: Option<FocusHandle>,
    _blur: Subscription,
}

impl Dropdown {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        icon: IconName,
        width: Pixels,
        content: impl Fn(&mut Context<Self>) -> AnyElement + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let blur = cx.on_blur(&focus_handle, window, Self::close);
        Self {
            id: id.into(),
            icon,
            variant: ButtonVariant::Ghost,
            width,
            content: Box::new(content),
            open: false,
            focus_handle,
            focused_before: None,
            _blur: blur,
        }
    }

    pub(crate) fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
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

    fn menu(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selector = format!("{}-menu", self.id);
        v_flex()
            .absolute()
            // Just below the app bar.
            .top(px(44.))
            .right_0()
            .w(self.width)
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
            .child((self.content)(cx))
    }
}

impl Render for Dropdown {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let button = Button::new(self.id.clone())
            .icon(self.icon)
            .variant(self.variant)
            // A click while the menu is open lands outside it, which closes it.
            .when(!self.open, |this| {
                this.on_click(cx.listener(|this, _, window, cx| this.open(window, cx)))
            });
        div()
            .relative()
            .flex_none()
            // Pressing the button must not drag the window.
            .occlude()
            .child(button)
            .when(self.open, |this| {
                this.child(deferred(self.menu(&theme, cx)))
            })
    }
}
