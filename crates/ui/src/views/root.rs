use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div, px,
};

use paperplane_core::{Label, LabelId, SystemLabel};

use crate::actions::{
    NewLabel, RenameLabel, Search, ShowDrafts, ShowImportant, ShowInbox, ShowSent,
};
use crate::store::{AppStore, Loadable, StoreEvent};
use crate::theme::{BODY_FONT, Theme};
use crate::views::account_menu::account_menu;
use crate::views::components::{Dropdown, window_controls};
use crate::views::layout::{h_flex, v_flex};
use crate::views::new_label::{NewLabelEvent, NewLabelForm};
use crate::views::pages::{MailPage, WelcomePage};
use crate::views::sidebar::sidebar;
use crate::window::report_focus;

const MESSAGE_TIME: Duration = Duration::from_secs(6);

pub(crate) struct RootView {
    focus_handle: FocusHandle,
    mail: Entity<MailPage>,
    /// Made when it first shows. Its intro is for someone new, so not once mail has shown.
    welcome: Option<Entity<WelcomePage>>,
    mail_shown: bool,
    account_menu: Entity<Dropdown>,
    last_message: Option<SharedString>,
    forget_message: Task<()>,
    /// The sidebar's form for a label, while it is open: under the Labels heading for a new
    /// one, or in place of the label it changes.
    label_form: Option<(Option<LabelId>, Entity<NewLabelForm>, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

impl RootView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        report_focus(window, cx);
        let store = AppStore::global(cx);
        let messages = cx.subscribe(&store, |this, _, event: &StoreEvent, cx| {
            if let StoreEvent::Error(message) | StoreEvent::Notice(message) = event {
                this.last_message = Some(message.clone().into());
                this.forget_message = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(MESSAGE_TIME).await;
                    let _ = this.update(cx, |this, cx| {
                        this.last_message = None;
                        cx.notify();
                    });
                });
                cx.notify();
            }
        });
        let observe = cx.observe(&store, |_, _, cx| cx.notify());
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            mail: cx.new(|cx| MailPage::new(focus_handle.clone(), window, cx)),
            focus_handle,
            welcome: None,
            mail_shown: false,
            account_menu: cx.new(|cx| account_menu(window, cx)),
            last_message: None,
            forget_message: Task::ready(()),
            label_form: None,
            _subscriptions: vec![messages, observe],
        }
    }

    fn new_label(&mut self, _: &NewLabel, window: &mut Window, cx: &mut Context<Self>) {
        self.open_label_form(None, window, cx);
    }

    fn rename_label(&mut self, action: &RenameLabel, window: &mut Window, cx: &mut Context<Self>) {
        let mut labels = AppStore::global(cx).read(cx).labels().iter();
        let label = labels.find(|l| l.id == action.0 && l.system().is_none());
        if let Some(label) = label.cloned() {
            self.open_label_form(Some(label), window, cx);
        }
    }

    fn open_label_form(
        &mut self,
        label: Option<Label>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        AppStore::global(cx).update(cx, |store, cx| {
            if !store.labels_expanded() {
                store.set_labels_expanded(true, cx);
            }
        });
        let editing = label.as_ref().map(|l| l.id);
        if self
            .label_form
            .as_ref()
            .is_none_or(|(open, _, _)| *open != editing)
        {
            let form = cx.new(|cx| match &label {
                Some(label) => NewLabelForm::editing(label, window, cx),
                None => NewLabelForm::new(window, cx),
            });
            let done = cx.subscribe_in(&form, window, |this, _, _: &NewLabelEvent, window, cx| {
                this.label_form = None;
                this.focus_handle.focus(window, cx);
                cx.notify();
            });
            self.label_form = Some((editing, form, done));
        }
        if let Some((_, form, _)) = &self.label_form {
            form.update(cx, |form, cx| form.focus(window, cx));
        }
        cx.notify();
    }
}

fn show_label(label: SystemLabel, cx: &mut App) {
    AppStore::global(cx).update(cx, |store, cx| store.select_system_label(label, cx));
}

impl Focusable for RootView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        let store = AppStore::global(cx);
        let (signed_in, page) = match store.read(cx).accounts_state() {
            // Not yet known, so either page could flash and go away.
            Loadable::Loading => (false, None),
            Loadable::Ready(accounts) if accounts.is_empty() => {
                let with_intro = !self.mail_shown;
                let welcome = self
                    .welcome
                    .get_or_insert_with(|| cx.new(|cx| WelcomePage::new(with_intro, window, cx)));
                (false, Some(welcome.clone().into_any_element()))
            }
            Loadable::Ready(_) | Loadable::Failed(_) => {
                self.mail_shown = true;
                (true, Some(self.mail.clone().into_any_element()))
            }
        };
        let content = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(page)
            .children(self.last_message.clone().map(|message| {
                h_flex()
                    .absolute()
                    .bottom_6()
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
            .on_action(|_: &ShowInbox, _, cx| show_label(SystemLabel::Inbox, cx))
            .on_action(|_: &ShowSent, _, cx| show_label(SystemLabel::Sent, cx))
            .on_action(|_: &ShowImportant, _, cx| show_label(SystemLabel::Important, cx))
            .on_action(|_: &ShowDrafts, _, cx| show_label(SystemLabel::Draft, cx))
            .on_action(cx.listener(|this, _: &Search, window, cx| {
                this.mail.update(cx, |mail, cx| mail.search(window, cx));
            }))
            // Here and not in the field, which loses the focus when a result is clicked.
            .on_key_down(|event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    AppStore::global(cx).update(cx, |store, cx| store.close_search(cx));
                }
            })
            .on_action(cx.listener(Self::new_label))
            .on_action(cx.listener(Self::rename_label))
            .size_full()
            .items_start()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(BODY_FONT)
            .children(signed_in.then(|| {
                let form = self
                    .label_form
                    .as_ref()
                    .map(|(editing, form, _)| (*editing, form.clone()));
                sidebar(self.account_menu.clone(), form, window, cx)
            }))
            .child(content)
            .children(window_controls(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use futures::executor::block_on;
    use gpui::{Modifiers, TestAppContext};
    use paperplane_core::{Appearance, Core};

    use super::*;
    use crate::test_support::{
        FailingSettings, click, core_with, core_with_mail, inbox_message, memory_core, start,
        wait_for_threads,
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
    async fn sidebar_items_and_shortcuts_show_their_label(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        assert_eq!(title(cx, &store).as_deref(), Some("Inbox"));

        for (item, label) in [
            ("label-SENT", "Sent"),
            ("label-Label_7", "Receipts"),
            ("label-INBOX", "Inbox"),
        ] {
            click(cx, item);
            assert_eq!(title(cx, &store).as_deref(), Some(label));
        }
        // Shortcuts work after a menu had the focus, too.
        click(cx, "accounts");
        cx.simulate_keystrokes("escape");
        for (keys, label) in [
            ("secondary-4", "Drafts"),
            ("secondary-3", "Important"),
            ("secondary-2", "Sent"),
            ("secondary-1", "Inbox"),
        ] {
            cx.simulate_keystrokes(keys);
            assert_eq!(title(cx, &store).as_deref(), Some(label));
        }
    }

    #[gpui::test]
    async fn the_labels_heading_folds_user_labels_away_and_remembers(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core.clone());
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();
        assert!(cx.debug_bounds("label-Label_7").is_some());

        for expanded in [false, true] {
            click(cx, "labels-heading");
            assert_eq!(cx.debug_bounds("label-Label_7").is_some(), expanded);
            assert!(cx.debug_bounds("label-INBOX").is_some());

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while block_on(core.preferences().labels_expanded()) != Ok(expanded) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the choice was never saved"
                );
                cx.run_until_parked();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    #[gpui::test]
    async fn the_plus_beside_labels_makes_a_label_or_says_why_not(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        let shown = |cx: &mut gpui::VisualTestContext, selector| {
            cx.run_until_parked();
            cx.debug_bounds(selector).is_some()
        };

        click(cx, "new-label-button");
        assert!(shown(cx, "new-label"));
        cx.simulate_keystrokes("escape");
        assert!(!shown(cx, "new-label"));
        assert!(shown(cx, "label-Label_7"), "the labels did not fold");

        click(cx, "new-label-button");
        cx.simulate_input("receipts");
        cx.simulate_keystrokes("enter");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !shown(cx, "new-label-error") {
            assert!(
                std::time::Instant::now() < deadline,
                "the name was never refused"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("Trips");
        assert!(!shown(cx, "new-label-error"), "typing clears it");
        cx.simulate_keystrokes("enter");
        // The label and the answer to the form come separately, in any order.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while shown(cx, "new-label") || !shown(cx, "label-Label_Trips") {
            assert!(
                std::time::Instant::now() < deadline,
                "the label was never made"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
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
        cx.simulate_keystrokes("secondary-n");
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
    async fn the_top_bar_button_switches_and_saves_the_theme(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        let store = start(cx, core.clone());
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        cx.run_until_parked();
        assert!(!is_dark(cx));

        for expected in [Appearance::Dark, Appearance::Light] {
            click(cx, "toggle-theme");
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
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        cx.run_until_parked();
        let windows = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| cx.windows().len());
        assert_eq!(windows(cx), 1);

        let compose = cx.debug_bounds("compose").unwrap();
        cx.simulate_click(compose.center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(windows(cx), 2);

        cx.simulate_keystrokes("secondary-n");
        cx.run_until_parked();
        assert_eq!(windows(cx), 3);
    }

    #[gpui::test]
    async fn a_store_error_shows_at_the_bottom(cx: &mut TestAppContext) {
        start(cx, core_with(FailingSettings::writes()));
        let (root, cx) = cx.add_window_view(RootView::new);
        cx.simulate_keystrokes("secondary-shift-l");
        cx.condition(&root, |root, _| root.last_message.is_some())
            .await;
    }
}
