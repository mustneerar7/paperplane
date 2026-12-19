use gpui::{
    AnyView, App, AppContext, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, px,
};

use crate::theme::{BODY_FONT, Theme};

pub(crate) struct Tooltip(SharedString);

impl Tooltip {
    pub(crate) fn build(text: SharedString, cx: &mut App) -> AnyView {
        cx.new(|_| Self(text)).into()
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_md()
            .font_family(BODY_FONT)
            .text_xs()
            .text_color(theme.text)
            .child(self.0.clone())
    }
}
