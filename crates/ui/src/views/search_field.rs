//! The field in the app bar that searches the titles of the selected account's threads. The
//! store holds what it says, and the search is over once the store forgets that.

use gpui::{
    App, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Render, Styled, Subscription, Window, div, px,
};

use crate::actions::SelectAll;
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{
    Button, ButtonSize, ButtonVariant, IconName, TextInput, TextInputEvent, icon,
};
use crate::views::layout::h_flex;

/// Leaves some of the app bar free to drag the window by.
pub(crate) const FIELD_WIDTH: Pixels = px(360.);
/// The caret is as tall as the line, so this is little more than the text.
const LINE_HEIGHT: Pixels = px(17.);

pub(crate) struct SearchField {
    input: Entity<TextInput>,
    _typing: Subscription,
}

impl SearchField {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Search titles")
                .quiet_placeholder()
        });
        let typing = cx.subscribe(&input, |_, input, event, cx| {
            let input = input.read(cx);
            if *event == TextInputEvent::Changed && !input.is_composing() {
                let text = input.text().to_owned();
                AppStore::global(cx).update(cx, |store, cx| store.set_search(text, cx));
            }
        });
        Self {
            input,
            _typing: typing,
        }
    }

    /// Puts the caret in the field, with its text selected so that typing replaces it.
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| {
            input.focus_handle(cx).focus(window, cx);
            input.select_all(&SelectAll, window, cx);
        });
    }

    pub(crate) fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }
}

impl Render for SearchField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        h_flex()
            .debug_selector(|| "search-field".to_owned())
            // Pressing it must not drag the window.
            .occlude()
            .w_full()
            .h(px(34.))
            .pl_3p5()
            .pr_1p5()
            .gap_2p5()
            .rounded(px(8.))
            .bg(theme.surface)
            .text_size(px(14.))
            .line_height(LINE_HEIGHT)
            // The text is less tall than the field, so a press beside it counts too.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.input.read(cx).focus_handle(cx).focus(window, cx);
                }),
            )
            .child(icon(IconName::MagnifyingGlass, px(16.), theme.text_muted).flex_none())
            .child(div().flex_1().min_w_0().child(self.input.clone()))
            .child(
                Button::new("close-search")
                    .icon(IconName::X)
                    .size(ButtonSize::Small)
                    .variant(ButtonVariant::OnSurface)
                    .tooltip("Close search")
                    .on_click(|_, _, cx| {
                        AppStore::global(cx).update(cx, |store, cx| store.close_search(cx));
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{Modifiers, OperatingSystem, TestAppContext, VisualTestContext, point, size};
    use paperplane_core::test_support::FakeMailProvider;
    use paperplane_core::{AccountId, Label, SystemLabel};

    use super::*;
    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, run_on, start, wait_for_threads,
    };
    use crate::views::RootView;

    const SIDEBAR: Pixels = px(240.);

    /// Two accounts, each with an invoice and two other threads, and the first one's Inbox open.
    async fn inbox(
        cx: &mut TestAppContext,
    ) -> (
        Entity<AppStore>,
        Arc<FakeMailProvider>,
        &mut VisualTestContext,
    ) {
        let messages = [("1", "March invoice"), ("2", "Hello"), ("3", "Lunch")]
            .map(|(id, subject)| inbox_message(id, id, subject));
        let emails = ["ada@example.com", "bob@example.com"];
        let (core, provider) = core_with_mail(&emails, messages.to_vec());
        let store = start(cx, core);
        let (_root, cx) = cx.add_window_view(RootView::new);
        cx.condition(&store, |store, _| store.is_synced()).await;
        wait_for_threads(cx, &store, 3).await;
        cx.run_until_parked();
        (store, provider, cx)
    }

    fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        cx.run_until_parked();
        cx.debug_bounds(selector).is_some()
    }

    fn text(store: &Entity<AppStore>, cx: &mut VisualTestContext) -> Option<String> {
        store.read_with(cx, |store, _| store.search_text().map(str::to_owned))
    }

    fn open_label(store: &Entity<AppStore>, cx: &mut VisualTestContext) -> Option<SystemLabel> {
        store.read_with(cx, |store, _| {
            store.selected_label().and_then(Label::system)
        })
    }

    #[gpui::test]
    async fn the_shortcut_and_the_button_open_a_field_to_type_in(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        for by_key in [true, false] {
            assert!(!shows(cx, "search-field"));
            if by_key {
                cx.simulate_keystrokes("secondary-f");
            } else {
                click(cx, "search");
            }
            assert!(shows(cx, "search-field"));
            assert!(!shows(cx, "search"), "the field has a glass of its own");
            wait_for_threads(cx, &store, 3).await;
            assert_eq!(open_label(&store, cx), Some(SystemLabel::Inbox));

            cx.simulate_input("invoice");
            wait_for_threads(cx, &store, 1).await;
            assert_eq!(open_label(&store, cx), None);
            // Its text is selected, so typing replaces it.
            cx.simulate_keystrokes("secondary-f");
            cx.simulate_input("l");
            assert_eq!(text(&store, cx).as_deref(), Some("l"));
            wait_for_threads(cx, &store, 2).await;
            cx.simulate_keystrokes("escape");
            wait_for_threads(cx, &store, 3).await;
        }
    }

    #[gpui::test]
    async fn the_field_is_in_the_middle_of_the_page_and_clear_of_the_buttons(
        cx: &mut TestAppContext,
    ) {
        for os in [OperatingSystem::Mac, OperatingSystem::Windows] {
            run_on(os, cx);
            let (_store, _provider, cx) = inbox(cx).await;
            cx.simulate_keystrokes("secondary-f");
            // The smallest window, and one with room to spare.
            for width in [px(973.), px(1600.)] {
                cx.simulate_resize(size(width, px(600.)));
                cx.run_until_parked();
                let field = cx.debug_bounds("search-field").unwrap();
                let button = cx.debug_bounds("toggle-theme").unwrap();
                assert_eq!(field.size.width, FIELD_WIDTH);
                assert!(field.right() < button.left(), "{os:?} at {width}");
                if os == OperatingSystem::Mac || width > px(973.) {
                    let page = (SIDEBAR + width) / 2.;
                    let off = (field.center().x - page).abs();
                    assert!(off < px(1.), "{os:?} at {width}: {off} off");
                }
            }
        }
    }

    #[gpui::test]
    async fn pressing_beside_the_text_goes_on_typing(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        cx.simulate_keystrokes("secondary-f");
        click(cx, "threads");
        let field = cx.debug_bounds("search-field").unwrap();
        let edge = field.origin + point(px(4.), px(4.));
        cx.simulate_click(edge, Modifiers::none());
        cx.simulate_input("lunch");
        assert_eq!(text(&store, cx).as_deref(), Some("lunch"));
    }

    #[gpui::test]
    async fn escape_the_x_and_any_label_close_it(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        for (close, label) in [
            ("escape", SystemLabel::Inbox),
            ("close-search", SystemLabel::Inbox),
            ("label-INBOX", SystemLabel::Inbox),
            ("label-SENT", SystemLabel::Sent),
            ("secondary-1", SystemLabel::Inbox),
        ] {
            cx.simulate_keystrokes("secondary-f");
            cx.simulate_input("invoice");
            wait_for_threads(cx, &store, 1).await;
            if close.starts_with("label") || close.starts_with("close") {
                click(cx, close);
            } else {
                cx.simulate_keystrokes(close);
            }
            assert!(!shows(cx, "search-field"), "{close}");
            assert_eq!(open_label(&store, cx), Some(label), "{close}");
            let listed = if label == SystemLabel::Inbox { 3 } else { 0 };
            wait_for_threads(cx, &store, listed).await;
            // The window has the focus back, so its shortcuts work.
            cx.simulate_keystrokes("secondary-2");
            assert_eq!(open_label(&store, cx), Some(SystemLabel::Sent), "{close}");
            cx.simulate_keystrokes("secondary-1");
            wait_for_threads(cx, &store, 3).await;
        }
    }

    #[gpui::test]
    async fn escape_closes_an_open_menu_before_the_search(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        cx.simulate_keystrokes("secondary-f");
        cx.simulate_input("invoice");
        wait_for_threads(cx, &store, 1).await;
        click(cx, "list-options");
        assert!(shows(cx, "toggle-previews"));
        cx.simulate_keystrokes("escape");
        assert!(!shows(cx, "toggle-previews"));
        assert!(shows(cx, "search-field"));
        cx.simulate_keystrokes("escape");
        assert!(!shows(cx, "search-field"));
    }

    #[gpui::test]
    async fn a_search_that_finds_nothing_says_so(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        cx.simulate_keystrokes("secondary-f");
        cx.simulate_input("zebra");
        wait_for_threads(cx, &store, 0).await;
        assert!(shows(cx, "nothing-found"));
        assert!(!shows(cx, "threads"));
        cx.simulate_keystrokes("secondary-a backspace");
        wait_for_threads(cx, &store, 3).await;
        assert!(!shows(cx, "nothing-found"));
        assert!(shows(cx, "search-field"), "only its text is gone");
    }

    #[gpui::test]
    async fn another_account_closes_and_clears_it(cx: &mut TestAppContext) {
        let (store, _provider, cx) = inbox(cx).await;
        cx.simulate_keystrokes("secondary-f");
        cx.simulate_input("invoice");
        wait_for_threads(cx, &store, 1).await;
        store.update(cx, |store, cx| store.select_account(AccountId::new(2), cx));
        assert!(!shows(cx, "search-field"));
        wait_for_threads(cx, &store, 3).await;
        cx.simulate_keystrokes("secondary-f");
        assert_eq!(text(&store, cx).as_deref(), Some(""));
    }

    #[gpui::test]
    async fn only_what_is_in_the_inbox_can_be_archived_from_the_results(cx: &mut TestAppContext) {
        let (store, provider, cx) = inbox(cx).await;
        cx.simulate_keystrokes("secondary-f");
        cx.simulate_input("invoice");
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();
        let row = store.read_with(cx, |store, _| match store.threads_state() {
            crate::store::Loadable::Ready(threads) => threads[0].id.get(),
            _ => unreachable!("the results are loaded"),
        });
        let [row, archive]: [&'static str; 2] =
            [format!("thread-{row}"), format!("archive-{row}")].map(|s| &*s.leak());
        let point_at_row = |cx: &mut VisualTestContext| {
            let target = cx.debug_bounds(row).expect(row).center();
            cx.simulate_mouse_move(target, None, Modifiers::none());
            finish_animations(cx);
        };
        point_at_row(cx);
        provider.take_calls();
        click(cx, archive);
        cx.condition(&store, |store, _| {
            !store.is_changing()
                && matches!(store.threads_state(), crate::store::Loadable::Ready(t)
                    if t.len() == 1 && t[0].labels.is_empty())
        })
        .await;
        point_at_row(cx);
        assert!(!shows(cx, archive));
        assert!(shows(cx, row), "it stays in the results");
    }
}
