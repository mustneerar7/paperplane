use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, px};

use crate::theme::Theme;
use crate::views::components::icon;
use crate::views::layout::{page_layout, v_flex};
use crate::views::navigation::Page;
use crate::views::samples::button_samples;

pub(crate) struct MailboxPage {
    page: Page,
}

impl MailboxPage {
    pub(crate) fn new(page: Page) -> Self {
        Self { page }
    }
}

impl Render for MailboxPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        if self.page == Page::Drafts {
            return page_layout(self.page.label()).child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(button_samples(theme)),
            );
        }
        page_layout(self.page.label()).child(
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .text_color(theme.text_muted)
                .child(icon(self.page.icon(), px(40.), theme.text_muted))
                .child(format!("Nothing in {} yet", self.page.label())),
        )
    }
}
