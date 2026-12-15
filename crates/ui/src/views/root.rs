use gpui::{
    AnyView, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};

use paperplane_core::SystemLabel;

use crate::actions::{ShowAccounts, ShowDrafts, ShowImportant, ShowInbox, ShowSent};
use crate::store::{AppStore, StoreEvent};
use crate::theme::{BODY_FONT, Theme};
use crate::views::layout::{h_flex, v_flex};
use crate::views::navigation::Page;
use crate::views::pages::{AccountsPage, MailPage};
use crate::views::sidebar::sidebar;
use crate::window::report_focus;

pub(crate) struct RootView {
    page: Page,
    focus_handle: FocusHandle,
    accounts: Entity<AccountsPage>,
    // Pages live as long as the window, so each keeps its state while another is shown.
    pages: Vec<(Page, AnyView)>,
    last_message: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl RootView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        report_focus(window, cx);
        let store = AppStore::global(cx);
        let messages = cx.subscribe(&store, |this, _, event: &StoreEvent, cx| {
            if let StoreEvent::Error(message) | StoreEvent::Notice(message) = event {
                this.last_message = Some(message.clone().into());
                cx.notify();
            }
        });
        let observe = cx.observe(&store, |_, _, cx| cx.notify());
        let accounts = cx.new(AccountsPage::new);
        let pages = vec![
            (Page::Mail, cx.new(MailPage::new).into()),
            (Page::Accounts, accounts.clone().into()),
        ];

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            page: Page::Mail,
            focus_handle,
            accounts,
            pages,
            last_message: None,
            _subscriptions: vec![messages, observe],
        }
    }

    pub(crate) fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        // Keys go to the focused element, so focus follows the page; otherwise the
        // counter's arrow keys would stay live on a page that doesn't show it.
        match page {
            Page::Accounts => self.accounts.focus_handle(cx).focus(window, cx),
            _ => self.focus_handle.focus(window, cx),
        }
        cx.notify();
    }

    fn show_label(&mut self, label: SystemLabel, window: &mut Window, cx: &mut Context<Self>) {
        AppStore::global(cx).update(cx, |store, cx| store.select_system_label(label, cx));
        self.show(Page::Mail, window, cx);
    }

    fn current_view(&self) -> AnyView {
        self.pages
            .iter()
            .find(|(page, _)| *page == self.page)
            .map(|(_, view)| view.clone())
            .expect("every page has a view")
    }
}

impl Focusable for RootView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let content = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.current_view())
            .children(self.last_message.clone().map(|message| {
                h_flex()
                    .absolute()
                    // Above the sync footer.
                    .bottom_12()
                    .w_full()
                    .justify_center()
                    .child(
                        // It lies over the page, which may be a list.
                        div()
                            .px_3()
                            .py_1p5()
                            .rounded(px(8.))
                            .bg(theme.surface)
                            .text_sm()
                            .text_color(theme.text_muted)
                            .child(message),
                    )
            }));

        h_flex()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ShowInbox, window, cx| {
                this.show_label(SystemLabel::Inbox, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowSent, window, cx| {
                this.show_label(SystemLabel::Sent, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowImportant, window, cx| {
                this.show_label(SystemLabel::Important, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowDrafts, window, cx| {
                this.show_label(SystemLabel::Draft, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowAccounts, window, cx| {
                this.show(Page::Accounts, window, cx)
            }))
            .size_full()
            .items_start()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(BODY_FONT)
            .child(sidebar(self.page, cx))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use futures::executor::block_on;
    use gpui::{Modifiers, TestAppContext};
    use paperplane_core::{Appearance, Core};

    use super::*;
    use crate::actions::Increment;
    use crate::store::Loadable;
    use crate::test_support::{
        FailingSettings, core_with, core_with_mail, inbox_message, memory_core, start,
        wait_for_counter, wait_for_threads,
    };
    use crate::views::label_look;

    fn title(cx: &mut gpui::VisualTestContext, store: &Entity<AppStore>) -> Option<String> {
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            store
                .selected_label()
                .map(|l| label_look(l).name.to_string())
        })
    }

    #[gpui::test]
    async fn sidebar_items_and_shortcuts_show_their_page(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        assert_eq!(title(cx, &store).as_deref(), Some("Inbox"));
        assert!(
            cx.debug_bounds("account-1").is_none(),
            "nothing to switch to"
        );

        for (item, page, label) in [
            ("label-SENT", Page::Mail, "Sent"),
            ("label-Label_7", Page::Mail, "Receipts"),
            ("nav-accounts", Page::Accounts, "Receipts"),
            ("label-INBOX", Page::Mail, "Inbox"),
        ] {
            let item = cx.debug_bounds(item).unwrap();
            cx.simulate_click(item.center(), Modifiers::none());
            assert_eq!(title(cx, &store).as_deref(), Some(label));
            root.read_with(cx, |root, _| assert_eq!(root.page, page));
        }

        cx.simulate_keystrokes("cmd-5");
        root.read_with(cx, |root, _| assert_eq!(root.page, Page::Accounts));
        for (keys, label) in [
            ("cmd-4", "Drafts"),
            ("cmd-3", "Important"),
            ("cmd-2", "Sent"),
            ("cmd-1", "Inbox"),
        ] {
            cx.simulate_keystrokes(keys);
            assert_eq!(title(cx, &store).as_deref(), Some(label));
            root.read_with(cx, |root, _| assert_eq!(root.page, Page::Mail));
        }
    }

    #[gpui::test]
    async fn a_second_account_brings_a_switcher(cx: &mut TestAppContext) {
        let emails = ["ada@example.com", "bob@example.com"];
        let (core, _provider) = core_with_mail(&emails, vec![inbox_message("m1", "t1", "Hi")]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();
        let bob = cx.debug_bounds("account-2").unwrap();
        cx.simulate_click(bob.center(), Modifiers::none());
        store.read_with(cx, |store, _| {
            assert_eq!(store.selected_account().unwrap().email, emails[1]);
        });
    }

    #[gpui::test]
    async fn without_an_account_the_mail_page_leads_to_sign_in(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let (root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| {
            matches!(store.accounts_state(), Loadable::Ready(_))
        })
        .await;
        cx.run_until_parked();
        let button = cx.debug_bounds("go-to-accounts").unwrap();
        cx.simulate_click(button.center(), Modifiers::none());
        root.read_with(cx, |root, _| assert_eq!(root.page, Page::Accounts));
    }

    #[gpui::test]
    async fn on_the_accounts_page_keys_and_actions_reach_the_counter(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let (root, cx) = cx.add_window_view(RootView::new);
        wait_for_counter(cx, &store, 0).await;

        cx.simulate_keystrokes("cmd-5");
        cx.simulate_keystrokes("up");
        wait_for_counter(cx, &store, 1).await;
        cx.dispatch_action(Increment);
        wait_for_counter(cx, &store, 2).await;

        root.read_with(cx, |root, cx| {
            let counter = root.accounts.read(cx).counter.read(cx);
            assert_eq!(counter.value_label(cx), "2");
        });

        // Leaving the page takes the arrow keys with it.
        cx.simulate_keystrokes("cmd-1 up");
        cx.run_until_parked();
        assert_eq!(store.read_with(cx, |store, _| store.counter()), Some(2));
    }

    #[gpui::test]
    async fn the_store_knows_whether_a_window_is_active(cx: &mut TestAppContext) {
        let store = start(cx, memory_core());
        let (_root, cx) = cx.add_window_view(RootView::new);
        let foreground = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            store.read_with(cx, |store, _| store.is_foreground())
        };
        cx.update(|window, _| window.activate_window());
        assert!(foreground(cx));
        // The new window takes over from this one.
        cx.simulate_keystrokes("cmd-n");
        assert!(foreground(cx));
        cx.update(|window, _| window.activate_window());
        assert!(foreground(cx));
        cx.deactivate_window();
        assert!(!foreground(cx));
    }

    fn is_dark(cx: &mut gpui::VisualTestContext) -> bool {
        cx.update(|_, cx| Theme::get(cx).is_dark)
    }

    async fn wait_for_saved(cx: &mut gpui::VisualTestContext, core: &Core, expected: Appearance) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while block_on(core.preferences().appearance()) != Ok(Some(expected)) {
            assert!(Instant::now() < deadline, "{expected:?} was never saved");
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui::test]
    async fn the_sidebar_button_switches_and_saves_the_theme(cx: &mut TestAppContext) {
        let core = memory_core();
        start(cx, core.clone());
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.run_until_parked();
        assert!(!is_dark(cx));

        for expected in [Appearance::Dark, Appearance::Light] {
            let toggle = cx.debug_bounds("toggle-theme").unwrap();
            cx.simulate_click(toggle.center(), Modifiers::none());
            cx.run_until_parked();
            assert_eq!(is_dark(cx), expected == Appearance::Dark);
            wait_for_saved(cx, &core, expected).await;
        }
    }

    #[gpui::test]
    async fn a_saved_theme_wins_over_the_system_one(cx: &mut TestAppContext) {
        let core = memory_core();
        block_on(core.preferences().set_appearance(Appearance::Dark)).unwrap();
        start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        assert!(is_dark(cx));
    }

    #[gpui::test]
    async fn compose_opens_a_new_window(cx: &mut TestAppContext) {
        start(cx, memory_core());
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.run_until_parked();
        let windows = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| cx.windows().len());
        assert_eq!(windows(cx), 1);

        let compose = cx.debug_bounds("compose").unwrap();
        cx.simulate_click(compose.center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(windows(cx), 2);

        cx.simulate_keystrokes("cmd-n");
        cx.run_until_parked();
        assert_eq!(windows(cx), 3);
    }

    #[gpui::test]
    async fn a_store_error_shows_at_the_bottom(cx: &mut TestAppContext) {
        let store = start(cx, core_with(FailingSettings::writes()));
        let (root, cx) = cx.add_window_view(RootView::new);
        wait_for_counter(cx, &store, 0).await;

        cx.simulate_keystrokes("cmd-5");
        cx.dispatch_action(Increment);
        cx.condition(&root, |root, _| root.last_message.is_some())
            .await;
    }
}
