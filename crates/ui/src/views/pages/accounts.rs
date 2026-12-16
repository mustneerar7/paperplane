use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render,
    Styled, Window,
};

use crate::theme::Theme;
use crate::views::accounts::AccountsView;
use crate::views::counter::CounterView;
use crate::views::layout::{page_layout, v_flex};

pub(crate) struct AccountsPage {
    pub(crate) counter: Entity<CounterView>,
    accounts: Entity<AccountsView>,
}

impl AccountsPage {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            counter: cx.new(CounterView::new),
            accounts: cx.new(AccountsView::new),
        }
    }
}

impl Focusable for AccountsPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.counter.focus_handle(cx)
    }
}

impl Render for AccountsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex()
            .px_8()
            .py_6()
            .gap_6()
            .child(self.counter.clone())
            .child(self.accounts.clone());
        page_layout("Accounts", None, body, Theme::get(cx))
    }
}
