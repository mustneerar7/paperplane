//! The About page of Settings: what the app is, which build this is, and updating it.

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use paperplane_core::UpdateState;

use crate::actions::{CheckForUpdates, RestartToUpdate};
use crate::store::AppStore;
use crate::theme::Theme;
use crate::views::components::{Button, ButtonVariant, IconName, heading, icon, switch};
use crate::views::compose::ComposeView;
use crate::views::layout::{h_flex, v_flex};

pub(super) fn page(theme: &Theme, cx: &App) -> AnyElement {
    let store = AppStore::global(cx).read(cx);
    v_flex()
        .size_full()
        // Sits a little above the middle, where the eye takes the middle to be.
        .pb_16()
        .items_center()
        .justify_center()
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
        .into_any_element()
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

    use gpui::{Entity, TestAppContext, VisualTestContext};
    use paperplane_core::test_support::{FakeUpdater, InMemorySettings};
    use paperplane_core::{CoreError, Timestamp, UpdateSupport};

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
        wait_for(cx, &store, |s| matches!(s, UpdateState::Idle { .. })).await;
        assert_eq!(shown(cx), ["check-for-updates", "automatic-updates"]);
        click(cx, "automatic-updates");
        let core = store.read_with(cx, |store, _| store.core());
        while core.updates().automatic().await.unwrap() {}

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
