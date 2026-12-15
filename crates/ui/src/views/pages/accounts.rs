use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render,
    Window,
};

use crate::views::accounts::AccountsView;
use crate::views::counter::CounterView;
use crate::views::layout::page_layout;
use crate::views::navigation::Page;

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
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        page_layout(Page::Accounts.label())
            .child(self.counter.clone())
            .child(self.accounts.clone())
    }
}
