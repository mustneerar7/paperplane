//! The three-dot menu in the app bar, with how the mail list looks.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, Dropdown, IconName, icon};
use crate::views::layout::h_flex;

pub(crate) fn list_options(window: &mut Window, cx: &mut Context<Dropdown>) -> Dropdown {
    Dropdown::new(
        "list-options",
        |_| {
            Button::new("list-options")
                .icon(IconName::DotsThree)
                .variant(ButtonVariant::Ghost)
                .into_any_element()
        },
        px(200.),
        options,
        window,
        cx,
    )
}

fn options(cx: &mut Context<Dropdown>) -> AnyElement {
    let theme = *Theme::get(cx);
    let shows_previews = AppStore::global(cx).read(cx).shows_previews();
    let check = shows_previews.then(|| icon(IconName::Check, px(14.), theme.text));
    let previews = h_flex()
        .id("toggle-previews")
        .debug_selector(|| "toggle-previews".to_owned())
        .gap_2()
        .px_2()
        .h(px(32.))
        .rounded(px(6.))
        .text_sm()
        .hover(move |style| style.bg(theme.surface))
        .on_click(cx.listener(move |menu, _, window, cx| {
            AppStore::global(cx).update(cx, |store, cx| {
                store.set_shows_previews(!shows_previews, cx);
            });
            menu.close(window, cx);
        }))
        .child(div().flex_none().size(px(14.)).children(check))
        .child("Show preview text");
    div().p_1().child(previews).into_any_element()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use futures::executor::block_on;
    use gpui::TestAppContext;

    use crate::test_support::{
        click, core_with_mail, finish_animations, inbox_message, start, wait_for_threads,
    };
    use crate::views::RootView;

    #[gpui::test]
    async fn previews_can_be_hidden_and_the_choice_is_saved(cx: &mut TestAppContext) {
        let messages = vec![inbox_message("m1", "t1", "Hello")];
        let (core, _provider) = core_with_mail(&["ada@example.com"], messages);
        let store = start(cx, core.clone());
        let (_root, cx) = cx.add_window_view(RootView::new);
        wait_for_threads(cx, &store, 1).await;
        cx.run_until_parked();
        let with_preview = cx.debug_bounds("thread-1").unwrap().size.height;
        assert!(cx.debug_bounds("preview-1").is_some());

        for shown in [false, true] {
            click(cx, "list-options");
            click(cx, "toggle-previews");
            finish_animations(cx);
            assert!(cx.debug_bounds("list-options-menu").is_none());
            assert_eq!(cx.debug_bounds("preview-1").is_some(), shown);
            let height = cx.debug_bounds("thread-1").unwrap().size.height;
            assert_eq!(height == with_preview, shown);

            let deadline = Instant::now() + Duration::from_secs(5);
            while block_on(core.preferences().shows_previews()) != Ok(shown) {
                assert!(Instant::now() < deadline, "the choice was never saved");
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[gpui::test]
    async fn a_saved_choice_applies_at_start(cx: &mut TestAppContext) {
        let (core, _provider) = core_with_mail(&["ada@example.com"], vec![]);
        block_on(core.preferences().set_shows_previews(false)).unwrap();
        let store = start(cx, core);
        store.read_with(cx, |store, _| assert!(!store.shows_previews()));
    }
}
