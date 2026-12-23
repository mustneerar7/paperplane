//! The Settings window: a tab for each page along the top, and the chosen page below. Every
//! change is saved as it is made.

pub(super) mod about;
mod accounts;
mod general;
mod signatures;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Div, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled, Subscription,
    TaskExt as _, Window, WindowBounds, WindowOptions, div, px, size,
};

pub(crate) use signatures::shown_name;

use crate::store::AppStore;
use crate::theme::{BODY_FONT, Theme};
use crate::views::components::{Dropdown, IconName, icon, window_controls};
use crate::views::layout::{h_flex, v_flex};
use crate::window::{moves_window, report_focus, titlebar};
use signatures::SignaturesPage;

/// Past this, a wider window leaves room around a page of options instead of stretching it.
const OPTIONS_WIDTH: Pixels = px(560.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Accounts,
    Signatures,
    About,
}

impl Page {
    const ALL: [Self; 4] = [Self::General, Self::Accounts, Self::Signatures, Self::About];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Accounts => "Accounts",
            Self::Signatures => "Signatures",
            Self::About => "About",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::General => IconName::GearSix,
            Self::Accounts => IconName::UserCircle,
            Self::Signatures => IconName::Signature,
            Self::About => IconName::Info,
        }
    }

    fn selector(self) -> &'static str {
        match self {
            Self::General => "settings-general",
            Self::Accounts => "settings-accounts",
            Self::Signatures => "settings-signatures",
            Self::About => "settings-about",
        }
    }
}

pub(crate) struct SettingsView {
    page: Page,
    appearance: Entity<Dropdown>,
    /// Kept while another page shows, so what is being typed there is not lost.
    signatures: Entity<SignaturesPage>,
    notes: about::Notes,
    _store: Subscription,
}

impl SettingsView {
    /// Opens the window, or brings forward the one that is open.
    pub(crate) fn open(cx: &mut App) {
        Self::open_on(None, cx);
    }

    /// Like `open`, and shows the Accounts page.
    pub(crate) fn open_accounts(cx: &mut App) {
        Self::open_on(Some(Page::Accounts), cx);
    }

    /// Like `open`, and shows the About page.
    pub(crate) fn open_about(cx: &mut App) {
        Self::open_on(Some(Page::About), cx);
    }

    /// `page` is the one to show, or `None` for the one the window is on.
    fn open_on(page: Option<Page>, cx: &mut App) {
        let mut windows = cx.windows().into_iter();
        if let Some(window) = windows.find_map(|window| window.downcast::<Self>()) {
            // Deferred, since the shortcut can come from that window, which is busy until then.
            cx.defer(move |cx| {
                let _ = window.update(cx, |view, window, cx| {
                    if let Some(page) = page {
                        view.page = page;
                        cx.notify();
                    }
                    window.activate_window();
                });
            });
            return;
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(720.), px(450.)),
                cx,
            ))),
            window_min_size: Some(size(px(640.), px(450.))),
            titlebar: Some(titlebar("Settings")),
            app_owns_titlebar_drag: true,
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                let mut view = Self::new(window, cx);
                view.page = page.unwrap_or(view.page);
                view
            })
        })
        .detach_and_log_err(cx);
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        report_focus(window, cx);
        Self {
            page: Page::General,
            appearance: cx.new(|cx| general::appearance_menu(window, cx)),
            signatures: cx.new(|cx| SignaturesPage::new(window, cx)),
            notes: about::Notes::default(),
            _store: cx.observe(&AppStore::global(cx), |_, _, cx| cx.notify()),
        }
    }

    fn header(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tabs = Page::ALL.map(|page| self.tab(page, theme, cx));
        moves_window(v_flex(), cx)
            .flex_none()
            .w_full()
            .py_1p5()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            // Keeps a click on a tab from moving the window.
            .child(h_flex().occlude().gap_0p5().children(tabs))
    }

    fn tab(&self, page: Page, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = page == self.page;
        let color = if selected {
            theme.text
        } else {
            theme.text_muted
        };
        let (hover, pressed) = (theme.surface, theme.surface_hover);
        v_flex()
            .id(page.selector())
            .debug_selector(|| page.selector().to_owned())
            .min_w(px(64.))
            .px_1p5()
            .py_1()
            .gap_0p5()
            .items_center()
            .rounded(px(6.))
            .text_size(px(11.))
            .text_color(color)
            .font_weight(FontWeight::MEDIUM)
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .when(selected, |this| this.bg(theme.surface))
            .child(icon(page.icon(), px(20.), color))
            .child(page.name())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.page = page;
                cx.notify();
            }))
    }

    fn page(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let sections = match self.page {
            Page::General => general::page(&self.appearance, theme, cx),
            Page::Accounts => accounts::page(theme, cx),
            Page::Signatures => return self.signatures.clone().into_any_element(),
            Page::About => return about::page(&mut self.notes, theme, cx),
        };
        div()
            .id("settings-options")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .max_w(OPTIONS_WIDTH)
                    .mx_auto()
                    .pt_4()
                    .pb_4()
                    .gap_4()
                    .children(sections),
            )
            .into_any_element()
    }
}

/// A group of options under its title.
fn section(title: &'static str, theme: &Theme) -> Div {
    v_flex().gap_1().child(
        div()
            .px_1()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_muted)
            .child(title),
    )
}

/// One option in a section: what it is, a line about it, and the control that changes it.
fn option(
    name: &'static str,
    about: &'static str,
    control: impl IntoElement,
    theme: &Theme,
) -> Div {
    let text = v_flex()
        .flex_1()
        .min_w_0()
        .text_size(px(13.))
        .child(name)
        .child(div().text_xs().text_color(theme.text_muted).child(about));
    h_flex().px_1().py_1p5().gap_4().child(text).child(control)
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::get(cx);
        v_flex()
            .size_full()
            .bg(theme.background)
            .font_family(BODY_FONT)
            .text_sm()
            .text_color(theme.text)
            .child(self.header(&theme, cx))
            .child(div().flex_1().min_h_0().px_5().child(self.page(&theme, cx)))
            .children(window_controls(window, cx))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use gpui::{TestAppContext, VisualTestContext};
    use paperplane_core::test_support::FakeMailProvider;
    use paperplane_core::{Appearance, Core};

    use super::*;
    use crate::actions::OpenSettings;
    use crate::test_support::{click, core_with_mail, inbox_message, start, wait_for_threads};

    pub(in crate::views::settings) async fn open_settings(
        cx: &mut TestAppContext,
        emails: &[&str],
    ) -> (
        Core,
        Arc<FakeMailProvider>,
        Entity<SettingsView>,
        VisualTestContext,
    ) {
        let (core, provider) = core_with_mail(emails, vec![inbox_message("m1", "t1", "Hi")]);
        let store = start(cx, core.clone());
        wait_for_threads(cx, &store, 1).await;
        cx.update(|cx| cx.dispatch_action(&OpenSettings));
        cx.run_until_parked();
        let window = cx
            .update(|cx| cx.windows().last().copied())
            .and_then(|window| window.downcast::<SettingsView>())
            .unwrap();
        let view = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (core, provider, view, cx)
    }

    fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
        cx.run_until_parked();
        cx.debug_bounds(selector).is_some()
    }

    #[gpui::test]
    async fn settings_opens_only_one_window(cx: &mut TestAppContext) {
        let (_core, _provider, _view, mut cx) = open_settings(cx, &["ada@example.com"]).await;
        let windows = cx.update(|_, cx| cx.windows().len());
        cx.simulate_keystrokes("secondary-,");
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| cx.windows().len()), windows);
    }

    #[gpui::test]
    async fn the_tabs_pick_the_page(cx: &mut TestAppContext) {
        let (_core, _provider, _view, mut cx) = open_settings(cx, &["ada@example.com"]).await;
        let cx = &mut cx;
        let pages = [
            ("settings-general", "show-previews"),
            ("settings-accounts", "settings-sign-out-1"),
            ("settings-signatures", "add-signature-1"),
            ("settings-about", "build"),
        ];
        assert!(shows(cx, pages[0].1), "General is the first page");
        for (page, part) in pages {
            click(cx, page);
            for (_, other) in pages {
                assert_eq!(shows(cx, other), other == part, "{other} on {page}");
            }
        }
    }

    #[gpui::test]
    async fn general_changes_the_look_and_the_preview_text(cx: &mut TestAppContext) {
        let (_core, _provider, _view, mut cx) = open_settings(cx, &["ada@example.com"]).await;
        let cx = &mut cx;
        let store = cx.update(|_, cx| AppStore::global(cx));
        let previews = store.read_with(cx, |store, _| store.shows_previews());
        click(cx, "show-previews");
        assert_eq!(
            store.read_with(cx, |store, _| store.shows_previews()),
            !previews
        );

        let look = |cx: &mut VisualTestContext| cx.update(|_, cx| Theme::get(cx).appearance());
        for appearance in [Appearance::Dark, Appearance::Light, Appearance::Light] {
            click(cx, "appearance");
            click(
                cx,
                match appearance {
                    Appearance::Dark => "appearance-dark",
                    Appearance::Light => "appearance-light",
                },
            );
            assert_eq!(look(cx), appearance);
            assert!(!shows(cx, "appearance-dark"), "the menu closed");
        }
    }

    #[gpui::test]
    async fn accounts_signs_an_account_out(cx: &mut TestAppContext) {
        let emails = ["ada@example.com", "bo@example.com"];
        let (_core, _provider, _view, mut cx) = open_settings(cx, &emails).await;
        let cx = &mut cx;
        let store = cx.update(|_, cx| AppStore::global(cx));
        click(cx, "settings-accounts");
        assert!(shows(cx, "settings-sign-out-1") && shows(cx, "settings-sign-out-2"));
        click(cx, "settings-sign-out-2");
        cx.condition(&store, |store, _| store.accounts().len() == 1)
            .await;
        assert!(shows(cx, "settings-sign-out-1") && !shows(cx, "settings-sign-out-2"));
    }
}
