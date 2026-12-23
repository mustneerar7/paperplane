//! The About page of Settings: what the app is, which build this is, and updating it.

use gpui::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use paperplane_core::UpdateState;
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};

use super::OPTIONS_WIDTH;
use crate::actions::{CheckForUpdates, RestartToUpdate};
use crate::html::{self, Document};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, IconName, heading, icon, switch};
use crate::views::compose::ComposeView;
use crate::views::layout::{h_flex, v_flex};

/// The release notes on the page, kept so that they are not read again for every frame.
#[derive(Default)]
pub(super) struct Notes {
    markdown: String,
    document: Option<Document>,
}

impl Notes {
    fn read(&mut self, markdown: &str, cx: &App) -> Option<&Document> {
        if self.markdown != markdown {
            markdown.clone_into(&mut self.markdown);
            let measure = html::measure(cx.text_system().clone());
            self.document = html::parse(&to_html(markdown), &measure);
        }
        self.document.as_ref()
    }
}

fn to_html(markdown: &str) -> String {
    let mut starts_item = false;
    let mut in_first_paragraph = false;
    let events = Parser::new(markdown).filter_map(|event| {
        let after_marker = std::mem::replace(&mut starts_item, false);
        match event {
            // The notes also stand on GitHub's page, where their headings can be larger.
            Event::Start(Tag::Heading {
                id, classes, attrs, ..
            }) => Some(Event::Start(Tag::Heading {
                level: HeadingLevel::H4,
                id,
                classes,
                attrs,
            })),
            Event::End(TagEnd::Heading(_)) => Some(Event::End(TagEnd::Heading(HeadingLevel::H4))),
            // Blank lines between items make each a paragraph, whose margin would push the text
            // below its bullet.
            Event::Start(Tag::Paragraph) if after_marker => {
                in_first_paragraph = true;
                None
            }
            Event::End(TagEnd::Paragraph) if in_first_paragraph => {
                in_first_paragraph = false;
                None
            }
            event => {
                starts_item = matches!(event, Event::Start(Tag::Item));
                Some(event)
            }
        }
    });
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events);
    html
}

/// The version to show notes of, and the notes: the new version's, or else this one's.
fn notes(store: &AppStore) -> Option<(&str, &str)> {
    let new = match store.update_state() {
        UpdateState::Available(update)
        | UpdateState::Downloading { update, .. }
        | UpdateState::Ready(update) => update
            .notes
            .as_deref()
            .map(|notes| (update.version.as_str(), notes)),
        _ => None,
    };
    new.or_else(|| Some((store.version(), store.release_notes()?)))
}

pub(super) fn page(read: &mut Notes, theme: &Theme, cx: &App) -> AnyElement {
    let store = AppStore::global(cx).read(cx);
    let notes = notes(store).and_then(|(version, markdown)| {
        let document = html::render(read.read(markdown, cx)?, "release-notes", cx);
        let title = format!("What's new in {version}");
        let notes = v_flex()
            .debug_selector(|| "release-notes".to_owned())
            .w_full()
            .max_w(OPTIONS_WIDTH)
            .gap_1()
            .child(div().px_1().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(theme.surface)
                    .child(document),
            );
        Some(notes)
    });
    let app = app(store, theme, cx);
    let Some(notes) = notes else {
        // Sits a little above the middle, where the eye takes the middle to be.
        let page = app.size_full().pb_16().justify_center();
        return page.into_any_element();
    };
    div()
        .id("about")
        .size_full()
        .overflow_y_scroll()
        .child(
            v_flex()
                .w_full()
                .pt_6()
                .pb_4()
                .gap_8()
                .items_center()
                .child(app)
                .child(notes),
        )
        .into_any_element()
}

fn app(store: &AppStore, theme: &Theme, cx: &App) -> Div {
    v_flex()
        .items_center()
        .text_center()
        .child(icon(IconName::PaperPlaneTilt, px(48.), theme.text))
        .child(heading("Paperplane").pt_4().text_2xl())
        .child(
            div()
                .debug_selector(|| "build".to_owned())
                .pt_2()
                .child(format!("Version {}", store.version())),
        )
        .child(
            div()
                .pt_1()
                .text_color(theme.text_muted)
                .child("Made with intention for human experience."),
        )
        .children(updates(store, theme, cx))
}

/// What is known about updates, in a sentence. `None` while there is nothing to say.
fn summary(state: &UpdateState, installs: bool) -> Option<SharedString> {
    let text = match state {
        UpdateState::Off | UpdateState::Idle { checked_at: None } => return None,
        UpdateState::Idle { .. } => "Paperplane is up to date.".into(),
        UpdateState::Checking => "Checking for updates…".into(),
        UpdateState::Available(update) if installs => {
            format!("Version {} is available.", update.version).into()
        }
        UpdateState::Available(update) => format!(
            "Version {} is available. Download it and replace the app to update.",
            update.version
        )
        .into(),
        UpdateState::Downloading { update, percent } => {
            format!("Downloading version {}… {percent}%", update.version).into()
        }
        UpdateState::Ready(update) => {
            format!("Version {} is ready to install.", update.version).into()
        }
        UpdateState::Failed(error) => error.user_message().into(),
    };
    Some(text)
}

fn updates(store: &AppStore, theme: &Theme, cx: &App) -> Option<AnyElement> {
    let (state, installs) = (store.update_state(), store.installs_updates());
    let check = |label: &'static str| {
        Button::new("check-for-updates")
            .label(label)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CheckForUpdates), cx))
    };
    let notes = |id: &'static str, label: &'static str, url: &str| {
        let url = url.to_owned();
        Button::new(id)
            .label(label)
            .on_click(move |_, _, cx| cx.open_url(&url))
    };
    let whats_new = |url: &str| notes("whats-new", "What's new", url).variant(ButtonVariant::Ghost);
    let buttons = match state {
        UpdateState::Off => return None,
        UpdateState::Idle { .. } => vec![check("Check for updates")],
        UpdateState::Checking | UpdateState::Downloading { .. } => vec![],
        UpdateState::Available(update) if installs => vec![
            Button::new("download-update")
                .label("Download")
                .variant(ButtonVariant::Primary)
                .on_click(|_, _, cx| AppStore::global(cx).read(cx).download_update()),
            whats_new(&update.notes_url),
        ],
        UpdateState::Available(update) => vec![
            notes(
                "open-download-page",
                "Open download page",
                &update.notes_url,
            )
            .variant(ButtonVariant::Primary),
        ],
        UpdateState::Ready(update) => vec![restart_button(cx), whats_new(&update.notes_url)],
        UpdateState::Failed(_) => vec![check("Try again")],
    };
    let automatic = store.automatic_updates();
    let choice = installs.then(|| {
        h_flex()
            .pt_4()
            .gap_3()
            .child("Download updates automatically")
            .child(
                switch("automatic-updates", automatic, theme).on_click(move |_, _, cx| {
                    AppStore::global(cx).update(cx, |store, cx| {
                        store.set_automatic_updates(!automatic, cx);
                    });
                }),
            )
    });
    let page = v_flex()
        .pt_6()
        .gap_3()
        .items_center()
        .children(summary(state, installs))
        .child(h_flex().gap_2().children(buttons))
        .children(choice);
    Some(page.into_any_element())
}

/// Waits for a message that is being sent, as quitting could cut it off.
pub(in crate::views) fn restart_button(cx: &App) -> Button {
    let button = Button::new("restart-to-update")
        .label("Restart to update")
        .variant(ButtonVariant::Primary);
    if ComposeView::is_any_sending(cx) {
        return button
            .disabled(true)
            .tooltip("Waiting for a message to send");
    }
    button.on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui::{Entity, TestAppContext, VisualTestContext};
    use paperplane_core::test_support::{FakeUpdater, InMemorySettings};
    use paperplane_core::{CoreError, Timestamp, UpdateInfo, UpdateSupport};

    use super::super::SettingsView;
    use super::*;
    use crate::test_support::{builder_with, click, start, wait_for_url};

    const BUTTONS: [&str; 6] = [
        "check-for-updates",
        "download-update",
        "open-download-page",
        "restart-to-update",
        "whats-new",
        "automatic-updates",
    ];

    /// Chooses "Check for Updates…", which opens this page.
    fn check(
        cx: &mut TestAppContext,
        updater: &Arc<FakeUpdater>,
    ) -> (Entity<AppStore>, VisualTestContext) {
        let settings = Arc::new(InMemorySettings::new());
        let core = builder_with(settings).updater(updater.clone());
        let store = start(cx, core.build().unwrap());
        cx.update(|cx| cx.dispatch_action(&CheckForUpdates));
        cx.run_until_parked();
        let window = cx.update(|cx| cx.windows().last().copied()).unwrap();
        assert!(window.downcast::<SettingsView>().is_some());
        (store, VisualTestContext::from_window(window, cx))
    }

    async fn wait_for(
        cx: &mut VisualTestContext,
        store: &Entity<AppStore>,
        reached: impl Fn(&UpdateState) -> bool,
    ) {
        cx.condition(store, |store, _| reached(store.update_state()))
            .await;
    }

    fn shown(cx: &mut VisualTestContext) -> Vec<&'static str> {
        cx.run_until_parked();
        BUTTONS
            .into_iter()
            .filter(|selector| cx.debug_bounds(selector).is_some())
            .collect()
    }

    #[gpui::test]
    async fn an_update_can_be_restarted_into_once_it_is_ready(cx: &mut TestAppContext) {
        let updater = Arc::new(FakeUpdater::new(UpdateSupport::Installs));
        updater.expect_check(Ok(Some(FakeUpdater::release("0.1.90"))));
        let download = updater.hold_download();
        let (store, mut cx) = check(cx, &updater);
        let cx = &mut cx;
        wait_for(cx, &store, |s| {
            matches!(s, UpdateState::Downloading { percent: 50, .. })
        })
        .await;
        assert_eq!(shown(cx), ["automatic-updates"]);

        download.send(Ok(())).unwrap();
        wait_for(cx, &store, |s| matches!(s, UpdateState::Ready(_))).await;
        assert_eq!(
            shown(cx),
            ["restart-to-update", "whats-new", "automatic-updates"]
        );
        let mut restarted = cx.cx.expect_restart();
        click(cx, "restart-to-update");
        assert!(restarted.try_recv().unwrap().is_some());
    }

    #[gpui::test]
    async fn where_the_app_cannot_install_it_links_to_the_release(cx: &mut TestAppContext) {
        let updater = Arc::new(FakeUpdater::new(UpdateSupport::AnnouncesOnly));
        updater.expect_check(Ok(Some(FakeUpdater::release("0.1.90"))));
        let (store, mut cx) = check(cx, &updater);
        let cx = &mut cx;
        wait_for(cx, &store, |s| matches!(s, UpdateState::Available(_))).await;
        assert_eq!(shown(cx), ["open-download-page"]);
        click(cx, "open-download-page");
        wait_for_url(cx, "https://releases.example/0.1.90").await;
    }

    #[gpui::test]
    async fn with_automatic_downloads_off_there_is_a_download_button(cx: &mut TestAppContext) {
        let updater = Arc::new(FakeUpdater::new(UpdateSupport::Installs));
        let (store, mut cx) = check(cx, &updater);
        let cx = &mut cx;
        // It is also idle before the check, which moves the switch while it runs.
        wait_for(cx, &store, |s| {
            matches!(
                s,
                UpdateState::Idle {
                    checked_at: Some(_)
                }
            )
        })
        .await;
        assert_eq!(shown(cx), ["check-for-updates", "automatic-updates"]);
        click(cx, "automatic-updates");
        let core = store.read_with(cx, |store, _| store.core());
        let deadline = Instant::now() + Duration::from_secs(5);
        while core.updates().automatic().await.unwrap() {
            assert!(Instant::now() < deadline, "the choice was never saved");
        }

        updater.expect_check(Ok(Some(FakeUpdater::release("0.1.90"))));
        click(cx, "check-for-updates");
        wait_for(cx, &store, |s| matches!(s, UpdateState::Available(_))).await;
        assert!(updater.downloaded().is_empty());
        click(cx, "download-update");
        wait_for(cx, &store, |s| matches!(s, UpdateState::Ready(_))).await;
    }

    #[gpui::test]
    async fn a_failed_check_can_be_tried_again(cx: &mut TestAppContext) {
        let updater = Arc::new(FakeUpdater::new(UpdateSupport::Installs));
        updater.expect_check(Err(CoreError::Network("offline".to_owned())));
        let (store, mut cx) = check(cx, &updater);
        let cx = &mut cx;
        wait_for(cx, &store, |s| matches!(s, UpdateState::Failed(_))).await;
        click(cx, "check-for-updates");
        wait_for(cx, &store, |s| {
            matches!(
                s,
                UpdateState::Idle {
                    checked_at: Some(_)
                }
            )
        })
        .await;
    }

    #[gpui::test]
    async fn the_notes_are_those_of_the_new_version_once_there_is_one(cx: &mut TestAppContext) {
        let updater = Arc::new(FakeUpdater::new(UpdateSupport::AnnouncesOnly));
        let core = builder_with(Arc::new(InMemorySettings::new()))
            .updater(updater.clone())
            .version("0.1.89")
            .release_notes("- **Old:** see [the page](https://example.com/old)\n");
        let store = start(cx, core.build().unwrap());
        cx.update(SettingsView::open_about);
        cx.run_until_parked();
        let window = cx.update(|cx| cx.windows().last().copied()).unwrap();
        let mut cx = VisualTestContext::from_window(window, cx);
        let cx = &mut cx;
        store.read_with(cx, |store, _| {
            assert_eq!(notes(store).map(|(version, _)| version), Some("0.1.89"));
        });
        assert!(cx.debug_bounds("release-notes").is_some());

        let new = UpdateInfo {
            notes: Some("## Bigger\n\nA new plane.".to_owned()),
            ..FakeUpdater::release("0.1.90")
        };
        updater.expect_check(Ok(Some(new)));
        click(cx, "check-for-updates");
        wait_for(cx, &store, |s| matches!(s, UpdateState::Available(_))).await;
        store.read_with(cx, |store, _| {
            let new = ("0.1.90", "## Bigger\n\nA new plane.");
            assert_eq!(notes(store), Some(new));
        });
        assert!(shown(cx).contains(&"open-download-page"));
        assert!(cx.debug_bounds("release-notes").is_some());
    }

    #[gpui::test]
    async fn a_build_without_notes_shows_none(cx: &mut TestAppContext) {
        let updater = Arc::new(FakeUpdater::new(UpdateSupport::AnnouncesOnly));
        updater.expect_check(Ok(Some(FakeUpdater::release("0.1.90"))));
        let (store, mut cx) = check(cx, &updater);
        let cx = &mut cx;
        wait_for(cx, &store, |s| matches!(s, UpdateState::Available(_))).await;
        assert_eq!(shown(cx), ["open-download-page"]);
        assert!(cx.debug_bounds("release-notes").is_none());
    }

    #[test]
    fn headings_in_the_notes_are_small() {
        assert_eq!(
            to_html("## Upgrading\n\n- **a:** b"),
            "<h4>Upgrading</h4>\n<ul>\n<li><strong>a:</strong> b</li>\n</ul>\n"
        );
    }

    #[test]
    fn blank_lines_between_items_leave_the_text_beside_its_bullet() {
        let html = to_html("- a\n\n- b\n\n  c");
        assert_eq!(html.matches("<li>").count(), 2, "{html}");
        assert_eq!(html.matches("<p>").count(), 1, "{html}");
        assert!(html.contains("<p>c</p>"), "{html}");
    }

    #[test]
    fn each_state_has_its_sentence() {
        let update = FakeUpdater::release("0.1.90");
        let checked_at = Some(Timestamp::from_millis(0));
        let downloading = UpdateState::Downloading {
            update: update.clone(),
            percent: 40,
        };
        let available = UpdateState::Available(update.clone());
        for (state, installs, expected) in [
            (UpdateState::Off, true, None),
            (UpdateState::Idle { checked_at: None }, true, None),
            (
                UpdateState::Idle { checked_at },
                true,
                Some("Paperplane is up to date."),
            ),
            (UpdateState::Checking, true, Some("Checking for updates…")),
            (
                available.clone(),
                true,
                Some("Version 0.1.90 is available."),
            ),
            (
                available,
                false,
                Some("Version 0.1.90 is available. Download it and replace the app to update."),
            ),
            (downloading, true, Some("Downloading version 0.1.90… 40%")),
            (
                UpdateState::Ready(update),
                true,
                Some("Version 0.1.90 is ready to install."),
            ),
            (
                UpdateState::Failed(CoreError::UpdateRejected("test".to_owned())),
                true,
                Some("This update could not be verified, so it was not installed."),
            ),
        ] {
            assert_eq!(summary(&state, installs).as_deref(), expected, "{state:?}");
        }
    }
}
