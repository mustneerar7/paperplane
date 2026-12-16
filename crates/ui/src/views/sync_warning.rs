//! The warning in the app bar while mail is not arriving, with a menu that says why.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Subscription, Window, deferred, div, px,
};
use paperplane_core::Account;

use crate::actions::{Refresh, ShowAccounts};
use crate::store::{AppStore, SyncProblem};
use crate::theme::Theme;
use crate::views::components::{Button, ButtonSize, ButtonVariant, IconName};
use crate::views::layout::{h_flex, v_flex};

pub(crate) struct SyncWarning {
    store: Entity<AppStore>,
    open: bool,
    focus_handle: FocusHandle,
    /// What had focus when the menu opened, which gets it back.
    focused_before: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

impl SyncWarning {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = AppStore::global(cx);
        let focus_handle = cx.focus_handle();
        let observe = cx.observe_in(&store, window, |this, store, window, cx| {
            // Or the menu would open by itself the next time something goes wrong.
            if store.read(cx).sync_problems().is_empty() {
                this.close(window, cx);
            }
            cx.notify();
        });
        let blur = cx.on_blur(&focus_handle, window, Self::close);
        Self {
            store,
            open: false,
            focus_handle,
            focused_before: None,
            _subscriptions: vec![observe, blur],
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.focused_before = window.focused(cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn menu(
        &self,
        problems: &[(Account, SyncProblem)],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let several_accounts = self.store.read(cx).has_several_accounts();
        let entries: Vec<_> = problems
            .iter()
            .enumerate()
            .map(|(i, (account, problem))| {
                v_flex()
                    .gap_1()
                    .p_4()
                    .when(i > 0, |this| this.border_t_1().border_color(theme.divider))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(problem.title()),
                    )
                    .when(several_accounts, |this| {
                        this.child(div().truncate().text_xs().child(account.email.clone()))
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(problem.message().to_owned()),
                    )
                    .child(
                        h_flex()
                            .pt_2()
                            .child(self.remedy(account, problem, theme, cx)),
                    )
            })
            .collect();
        v_flex()
            .absolute()
            // Just below the app bar.
            .top(px(44.))
            .right_0()
            .w(px(300.))
            .track_focus(&self.focus_handle)
            .debug_selector(|| "sync-warning-menu".to_owned())
            // The menu lies over the mail list.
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
            .children(entries)
    }

    fn remedy(
        &self,
        account: &Account,
        problem: &SyncProblem,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = account.id.get();
        match problem {
            SyncProblem::SignedOut => Button::new(format!("fix-sign-in-{id}"))
                .label("Go to Accounts")
                .size(ButtonSize::Small)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close(window, cx);
                    window.dispatch_action(Box::new(ShowAccounts), cx);
                }))
                .into_any_element(),
            SyncProblem::Failed { retrying: true, .. } => h_flex()
                .h(px(24.))
                .text_xs()
                .text_color(theme.text_muted)
                .child("Trying again…")
                .into_any_element(),
            SyncProblem::Failed { .. } => Button::new(format!("retry-sync-{id}"))
                .label("Try again")
                .size(ButtonSize::Small)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Refresh), cx))
                .into_any_element(),
        }
    }
}

impl Render for SyncWarning {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let problems = self.store.read(cx).sync_problems();
        let warning = (!problems.is_empty()).then(|| {
            let button = Button::new("sync-warning")
                .icon(IconName::Warning)
                .variant(ButtonVariant::Attention)
                // A click while the menu is open lands outside it, which closes it.
                .when(!self.open, |this| {
                    this.on_click(cx.listener(|this, _, window, cx| this.open(window, cx)))
                });
            div()
                .relative()
                // Pressing the button must not drag the window.
                .occlude()
                .child(button)
                .when(self.open, |this| {
                    this.child(deferred(self.menu(&problems, &theme, cx)))
                })
        });
        div().flex_none().children(warning)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use paperplane_core::AccountStatus;

    use super::*;
    use crate::test_support::{core_with_mail, inbox_message, start, wait_for_threads};
    use crate::views::RootView;

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.run_until_parked();
        let target = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(target.center(), Modifiers::none());
        cx.run_until_parked();
    }

    fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        cx.run_until_parked();
        cx.debug_bounds(selector).is_some()
    }

    #[gpui::test]
    async fn a_failed_sync_shows_a_warning_until_a_retry_works(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, provider) = core_with_mail(&["ada@example.com"], messages);
        provider.go_offline_after(Some(0));
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| {
            let problems = store.sync_problems();
            matches!(&problems[..], [(_, SyncProblem::Failed { .. })])
        })
        .await;
        assert!(!shows(cx, "sync-warning-menu"));

        click(cx, "sync-warning");
        assert!(shows(cx, "sync-warning-menu"));
        cx.condition(&store, |store, _| !store.is_syncing()).await;
        provider.go_offline_after(None);
        click(cx, "retry-sync-1");
        wait_for_threads(cx, &store, 1).await;
        cx.condition(&store, |store, _| store.is_synced()).await;
        assert!(!shows(cx, "sync-warning-menu"));
        assert!(!shows(cx, "sync-warning"));
    }

    #[gpui::test]
    async fn the_menu_closes_and_leads_to_accounts(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        assert!(!shows(cx, "sync-warning"));
        store.update(cx, |store, cx| {
            let id = store.selected_account().unwrap().id;
            store.apply_account_status(id, AccountStatus::NeedsReauth, cx);
        });

        // The button itself, the escape key and a click elsewhere.
        click(cx, "sync-warning");
        assert!(shows(cx, "sync-warning-menu"));
        click(cx, "sync-warning");
        assert!(!shows(cx, "sync-warning-menu"));
        click(cx, "sync-warning");
        cx.simulate_keystrokes("escape");
        assert!(!shows(cx, "sync-warning-menu"));
        click(cx, "sync-warning");
        click(cx, "label-SENT");
        assert!(!shows(cx, "sync-warning-menu"));

        click(cx, "sync-warning");
        click(cx, "fix-sign-in-1");
        assert!(shows(cx, "increment"), "the accounts page is showing");
        // Focus went with the page, so shortcuts still work.
        cx.simulate_keystrokes("cmd-1");
        assert!(shows(cx, "sync-warning"));
        assert!(!shows(cx, "sync-warning-menu"));
    }
}
