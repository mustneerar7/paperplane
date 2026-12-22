//! Restarting into a new version, and installing it while the app quits.

use std::future::Future;

use gpui::{App, Global};

use crate::store::AppStore;
use crate::views::ComposeView;

/// Set once the user asked for a restart, so that the quit hook knows it from a plain quit.
struct Restarting;

impl Global for Restarting {}

/// Quits, installs the update and opens the new version. Does nothing while a message is being
/// sent, as quitting could cut it off.
pub(crate) fn restart(cx: &mut App) {
    if ComposeView::is_any_sending(cx) {
        return;
    }
    let Some(update) = AppStore::global(cx).read(cx).staged_update() else {
        return;
    };
    cx.set_global(Restarting);
    match update.restart_path() {
        Some(path) => {
            cx.set_restart_path(path);
            cx.restart();
        }
        None => cx.quit(),
    }
}

/// What the app does when it quits. GPUI runs the future after it has dropped the windows, and
/// with them core, so nothing uses the app's files when the update replaces them. GPUI waits
/// for it only briefly.
pub(crate) fn on_quit(cx: &mut App) -> impl Future<Output = ()> + use<> {
    ComposeView::save_all(cx);
    let update = AppStore::global(cx).read(cx).staged_update();
    let restart = cx.has_global::<Restarting>();
    AppStore::release(cx);
    async move {
        let Some(update) = update else {
            return;
        };
        match update.install(restart) {
            Ok(()) => tracing::info!("installed the update"),
            Err(error) => tracing::error!(%error, "could not install the update"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, Weak};

    use gpui::TestAppContext;
    use paperplane_core::test_support::{FakeUpdater, InMemorySettings};
    use paperplane_core::{
        CoreResult, DownloadProgress, ProviderFuture, StagedUpdate, UpdateInfo, UpdateState,
        UpdateSupport, Updater,
    };

    use super::*;
    use crate::test_support::{builder_with, start};

    /// An update that notes whether core was gone when it was installed.
    struct Probe {
        restart_path: Option<PathBuf>,
        settings: Weak<InMemorySettings>,
        installs: Arc<Mutex<Vec<Install>>>,
    }

    #[derive(Debug, PartialEq)]
    struct Install {
        restart: bool,
        core_was_gone: bool,
    }

    impl StagedUpdate for Probe {
        fn restart_path(&self) -> Option<PathBuf> {
            self.restart_path.clone()
        }

        fn install(&self, restart: bool) -> CoreResult<()> {
            self.installs.lock().unwrap().push(Install {
                restart,
                core_was_gone: self.settings.upgrade().is_none(),
            });
            Ok(())
        }
    }

    struct ProbeUpdater(Arc<Probe>);

    impl Updater for ProbeUpdater {
        fn support(&self) -> UpdateSupport {
            UpdateSupport::Installs
        }

        fn check(&self) -> ProviderFuture<Option<UpdateInfo>> {
            Box::pin(async { Ok(Some(FakeUpdater::release("0.1.90"))) })
        }

        fn stage(
            &self,
            _update: &UpdateInfo,
            _progress: DownloadProgress,
        ) -> ProviderFuture<Arc<dyn StagedUpdate>> {
            let staged = self.0.clone();
            Box::pin(async move { Ok(staged as Arc<dyn StagedUpdate>) })
        }
    }

    /// Starts the app with an update that is ready.
    async fn ready(
        cx: &mut TestAppContext,
        restart_path: Option<PathBuf>,
    ) -> Arc<Mutex<Vec<Install>>> {
        let settings = Arc::new(InMemorySettings::new());
        let installs = Arc::default();
        let probe = Probe {
            restart_path,
            settings: Arc::downgrade(&settings),
            installs: Arc::clone(&installs),
        };
        let updater = Arc::new(ProbeUpdater(Arc::new(probe)));
        let core = builder_with(settings).updater(updater).build().unwrap();
        let store = start(cx, core);
        cx.update(|cx| cx.on_app_quit(on_quit).detach());
        store.read_with(cx, |store, _| store.check_for_updates());
        cx.condition(&store, |store, _| {
            matches!(store.update_state(), UpdateState::Ready(_))
        })
        .await;
        drop(store);
        installs
    }

    #[gpui::test]
    async fn quitting_installs_after_core_has_stopped(cx: &mut TestAppContext) {
        let installs = ready(cx, None).await;
        assert!(installs.lock().unwrap().is_empty());
        cx.quit();
        assert_eq!(
            *installs.lock().unwrap(),
            [Install {
                restart: false,
                core_was_gone: true
            }]
        );
    }

    #[gpui::test]
    async fn restarting_opens_the_new_version(cx: &mut TestAppContext) {
        let app = PathBuf::from("/Applications/Paperplane.app");
        let installs = ready(cx, Some(app.clone())).await;
        let mut restarted = cx.expect_restart();
        cx.update(restart);
        assert_eq!(restarted.try_recv().unwrap().unwrap().0, Some(app));
        cx.quit();
        assert!(installs.lock().unwrap()[0].restart);
    }

    #[gpui::test]
    async fn an_installer_that_restarts_by_itself_is_told_to(cx: &mut TestAppContext) {
        let installs = ready(cx, None).await;
        cx.update(restart);
        cx.quit();
        assert!(installs.lock().unwrap()[0].restart);
    }

    #[gpui::test]
    async fn without_an_update_quitting_only_quits(cx: &mut TestAppContext) {
        start(cx, crate::test_support::memory_core());
        cx.update(|cx| cx.on_app_quit(on_quit).detach());
        cx.update(restart);
        cx.quit();
    }
}
