//! Decides when to look for a new release and what to do with one. How to find, verify and
//! install it is up to the [`Updater`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::{Instant, sleep_until};

use crate::Inner;
use crate::error::{CoreError, CoreResult};
use crate::events::{CoreEvent, EventBus};
use crate::model::{SettingKey, Timestamp, UpdateInfo, UpdateState, UpdateSupport};
use crate::ports::{SettingsRepository, StagedUpdate, Updater};
use crate::runtime::{CoreTask, blocking};

/// Leaves the start of the app to the first sync.
const FIRST_CHECK: Duration = Duration::from_secs(30);

const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// Spreads the checks of all the apps out.
const JITTER: Duration = Duration::from_secs(30 * 60);

const RETRY: Duration = Duration::from_secs(30 * 60);

/// Once an update is ready, only a long session makes a newer one worth looking for.
const INTERVAL_WHEN_READY: Duration = Duration::from_secs(24 * 60 * 60);

/// Finds and downloads new releases; get one from [`crate::Core::updates`].
#[derive(Debug, Clone, Copy)]
pub struct UpdateService<'a> {
    inner: &'a Inner,
}

impl<'a> UpdateService<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// Looks for releases from now on. Calling it again does nothing.
    pub fn start(&self) {
        let updates = &self.inner.updates;
        let Some(updater) = updates.updater.clone() else {
            return;
        };
        if !updates.started.swap(true, Ordering::Relaxed) {
            let run = updates.clone().run(updater);
            self.inner.runtime.handle().spawn(run);
        }
    }

    pub fn state(&self) -> UpdateState {
        self.inner.updates.shared().state.clone()
    }

    /// Whether this app can install an update by itself.
    pub fn installs(&self) -> bool {
        self.inner.updates.installs()
    }

    /// Looks for a release at once, and shows it when that fails.
    pub fn check_now(&self) {
        self.inner.updates.check_now();
    }

    /// Downloads the available release.
    pub fn download(&self) {
        self.inner.updates.download();
    }

    /// Tells core that the user came back to the app. A computer that slept has missed
    /// checks, as timers stop meanwhile.
    pub fn catch_up(&self) {
        self.inner.updates.catch_up(Timestamp::now());
    }

    /// The release to install when the app quits.
    pub fn staged(&self) -> Option<Arc<dyn StagedUpdate>> {
        let shared = self.inner.updates.shared();
        shared.staged.as_ref().map(|staged| staged.update.clone())
    }

    /// Whether releases are downloaded by themselves; they are until the user turns it off.
    pub fn automatic(&self) -> CoreTask<bool> {
        let settings = self.inner.settings.clone();
        self.inner
            .runtime
            .spawn_blocking(move || is_automatic(&*settings))
    }

    pub fn set_automatic(&self, automatic: bool) -> CoreTask<()> {
        let settings = self.inner.settings.clone();
        let updates = self.inner.updates.clone();
        self.inner.runtime.spawn_blocking(move || {
            settings.set(SettingKey::AutomaticUpdates, &automatic.to_string())?;
            if automatic {
                updates.download();
            }
            Ok(())
        })
    }
}

fn is_automatic(settings: &dyn SettingsRepository) -> CoreResult<bool> {
    let raw = settings.get(SettingKey::AutomaticUpdates)?;
    Ok(raw.as_deref() != Some("false"))
}

pub(crate) struct Updates {
    updater: Option<Arc<dyn Updater>>,
    settings: Arc<dyn SettingsRepository>,
    bus: EventBus,
    started: AtomicBool,
    shared: Mutex<Shared>,
    wake: Notify,
}

struct Shared {
    state: UpdateState,
    staged: Option<Staged>,
    /// The user asked for a check, and hears about it if it fails.
    check_asked: bool,
    download_asked: bool,
    catch_up: bool,
    tried_at: Option<Timestamp>,
}

struct Staged {
    version: String,
    update: Arc<dyn StagedUpdate>,
}

enum Work {
    Check,
    Download(UpdateInfo),
}

impl Updates {
    pub(crate) fn new(
        updater: Option<Arc<dyn Updater>>,
        settings: Arc<dyn SettingsRepository>,
        bus: EventBus,
    ) -> Self {
        let state = match updater {
            Some(_) => UpdateState::Idle { checked_at: None },
            None => UpdateState::Off,
        };
        Self {
            updater,
            settings,
            bus,
            started: AtomicBool::new(false),
            shared: Mutex::new(Shared {
                state,
                staged: None,
                check_asked: false,
                download_asked: false,
                catch_up: false,
                tried_at: None,
            }),
            wake: Notify::new(),
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn installs(&self) -> bool {
        let updater = self.updater.as_ref();
        updater.is_some_and(|updater| updater.support() == UpdateSupport::Installs)
    }

    fn check_now(&self) {
        let mut shared = self.shared();
        match shared.state {
            UpdateState::Off | UpdateState::Downloading { .. } => {}
            // The running check answers this one too.
            UpdateState::Checking => shared.check_asked = true,
            _ => {
                shared.check_asked = true;
                self.wake.notify_one();
            }
        }
    }

    fn download(&self) {
        let mut shared = self.shared();
        if self.installs() && matches!(shared.state, UpdateState::Available(_)) {
            shared.download_asked = true;
            self.wake.notify_one();
        }
    }

    fn catch_up(&self, now: Timestamp) {
        let mut shared = self.shared();
        let waited = shared.tried_at.map(|tried| {
            let millis = now.as_millis().saturating_sub(tried.as_millis());
            Duration::from_millis(u64::try_from(millis).unwrap_or(0))
        });
        // Before the first check, the timer is about to run out anyway.
        if waited.is_some_and(|waited| waited >= pause(true, shared.staged.is_some())) {
            shared.catch_up = true;
            self.wake.notify_one();
        }
    }

    // One loop does all the work, so no two checks or downloads can overlap.
    async fn run(self: Arc<Self>, updater: Arc<dyn Updater>) {
        let mut due = Instant::now() + FIRST_CHECK;
        loop {
            let timer = tokio::select! {
                () = sleep_until(due) => true,
                () = self.wake.notified() => false,
            };
            match self.next_work(timer) {
                None => {}
                Some(Work::Download(update)) => self.stage(&updater, update, true).await,
                Some(Work::Check) => {
                    let worked = self.check(&updater).await;
                    let ready = self.shared().staged.is_some();
                    let jitter = JITTER.mul_f64(fastrand::f64());
                    due = Instant::now() + pause(worked, ready) + jitter;
                }
            }
        }
    }

    fn next_work(&self, timer: bool) -> Option<Work> {
        let mut shared = self.shared();
        let download = std::mem::take(&mut shared.download_asked);
        let catch_up = std::mem::take(&mut shared.catch_up);
        if let (true, UpdateState::Available(update)) = (download, &shared.state) {
            return Some(Work::Download(update.clone()));
        }
        (timer || catch_up || shared.check_asked).then_some(Work::Check)
    }

    /// Whether the check got an answer. A known update stays on show meanwhile.
    async fn check(self: &Arc<Self>, updater: &Arc<dyn Updater>) -> bool {
        let before = {
            let mut shared = self.shared();
            let before = shared.state.clone();
            if matches!(before, UpdateState::Idle { .. } | UpdateState::Failed(_)) {
                self.show(&mut shared, UpdateState::Checking);
            }
            before
        };
        let found = updater.check().await;
        let automatic = self.installs() && self.is_automatic().await;

        let (update, asked) = {
            let mut shared = self.shared();
            let now = Timestamp::now();
            let asked = std::mem::take(&mut shared.check_asked);
            shared.tried_at = Some(now);
            match found {
                Err(error) => {
                    tracing::warn!(%error, "could not check for updates");
                    if shared.state == UpdateState::Checking {
                        let rejected = matches!(error, CoreError::UpdateRejected(_));
                        let state = if asked || rejected {
                            UpdateState::Failed(error)
                        } else {
                            before
                        };
                        self.show(&mut shared, state);
                    }
                    return false;
                }
                // A release that was taken back must not be installed either.
                Ok(None) => {
                    shared.staged = None;
                    let checked_at = Some(now);
                    self.show(&mut shared, UpdateState::Idle { checked_at });
                    return true;
                }
                Ok(Some(update)) => {
                    let staged = shared.staged.as_ref();
                    if staged.is_some_and(|staged| staged.version == update.version) {
                        return true;
                    }
                    tracing::info!(version = %update.version, "found an update");
                    if !automatic {
                        shared.staged = None;
                        self.show(&mut shared, UpdateState::Available(update));
                        return true;
                    }
                    (update, asked)
                }
            }
        };
        self.stage(updater, update, asked).await;
        true
    }

    /// Downloads the update. An older one that is ready stays so until this one is, too.
    async fn stage(self: &Arc<Self>, updater: &Arc<dyn Updater>, update: UpdateInfo, asked: bool) {
        let replaces = {
            let mut shared = self.shared();
            let replaces = shared.staged.is_some();
            if !replaces {
                let update = update.clone();
                self.show(&mut shared, UpdateState::Downloading { update, percent: 0 });
            }
            replaces
        };
        let progress = {
            let (updates, update) = (self.clone(), update.clone());
            Arc::new(move |done: u64| {
                let mut shared = updates.shared();
                if matches!(shared.state, UpdateState::Downloading { .. }) {
                    let (update, percent) = (update.clone(), percent(done, update.size));
                    updates.show(&mut shared, UpdateState::Downloading { update, percent });
                }
            })
        };
        let result = updater.stage(&update, progress).await;

        let mut shared = self.shared();
        match result {
            Ok(staged) => {
                tracing::info!(version = %update.version, "an update is ready to install");
                shared.staged = Some(Staged {
                    version: update.version.clone(),
                    update: staged,
                });
                self.show(&mut shared, UpdateState::Ready(update));
            }
            Err(error) => {
                tracing::warn!(version = %update.version, %error, "could not get an update");
                if replaces {
                    return;
                }
                let rejected = matches!(error, CoreError::UpdateRejected(_));
                let state = if asked || rejected {
                    UpdateState::Failed(error)
                } else {
                    UpdateState::Available(update)
                };
                self.show(&mut shared, state);
            }
        }
    }

    async fn is_automatic(&self) -> bool {
        let settings = self.settings.clone();
        blocking(move || is_automatic(&*settings))
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "could not read whether to download updates; doing so");
                true
            })
    }

    fn show(&self, shared: &mut Shared, state: UpdateState) {
        if shared.state != state {
            shared.state = state.clone();
            self.bus.emit(CoreEvent::UpdateChanged(state));
        }
    }
}

fn pause(worked: bool, ready: bool) -> Duration {
    match (worked, ready) {
        (false, _) => RETRY,
        (true, false) => INTERVAL,
        (true, true) => INTERVAL_WHEN_READY,
    }
}

fn percent(done: u64, size: u64) -> u8 {
    let percent = done.saturating_mul(100) / size.max(1);
    u8::try_from(percent.min(100)).unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;
    use tokio::task::{JoinHandle, yield_now};

    use super::*;
    use crate::events::EventReceiver;
    use crate::services::fixture::Fixture;
    use crate::test_support::{FakeUpdater, InMemorySettings};

    const HOUR: u64 = 60 * 60;

    /// The loop on tokio's paused clock, which jumps to the next timer whenever everything
    /// else waits.
    struct Timed {
        updater: Arc<FakeUpdater>,
        settings: Arc<InMemorySettings>,
        updates: Arc<Updates>,
        events: EventReceiver,
        start: Instant,
        task: JoinHandle<()>,
    }

    impl Drop for Timed {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl Timed {
        fn new(support: UpdateSupport) -> Self {
            let updater = Arc::new(FakeUpdater::new(support));
            let settings = Arc::new(InMemorySettings::new());
            let bus = EventBus::new();
            let events = bus.subscribe();
            let updates = Updates::new(Some(updater.clone()), settings.clone(), bus);
            let updates = Arc::new(updates);
            Self {
                task: tokio::spawn(updates.clone().run(updater.clone())),
                updater,
                settings,
                updates,
                events,
                start: Instant::now(),
            }
        }

        async fn next(&mut self) -> UpdateState {
            match self.events.recv().await.unwrap() {
                CoreEvent::UpdateChanged(state) => state,
                other => panic!("unexpected {other:?}"),
            }
        }

        async fn wait_for(&mut self, state: &UpdateState) {
            while self.next().await != *state {}
        }

        async fn wait_until(&self, second: u64) {
            sleep_until(self.start + Duration::from_secs(second)).await;
            for _ in 0..20 {
                yield_now().await;
            }
        }

        fn state(&self) -> UpdateState {
            self.updates.shared().state.clone()
        }
    }

    fn release(version: &str) -> UpdateInfo {
        FakeUpdater::release(version)
    }

    fn found(version: &str) -> CoreResult<Option<UpdateInfo>> {
        Ok(Some(release(version)))
    }

    fn offline() -> CoreError {
        CoreError::Network("offline".to_owned())
    }

    fn rejected() -> CoreError {
        CoreError::UpdateRejected("bad signature".to_owned())
    }

    #[tokio::test(start_paused = true)]
    async fn checks_come_soon_after_the_start_and_then_every_six_hours() {
        let t = Timed::new(UpdateSupport::Installs);
        t.wait_until(29).await;
        assert_eq!(t.updater.checked(), 0);
        t.wait_until(31).await;
        assert_eq!(t.updater.checked(), 1);
        assert!(matches!(
            t.state(),
            UpdateState::Idle {
                checked_at: Some(_)
            }
        ));
        t.wait_until(6 * HOUR).await;
        assert_eq!(t.updater.checked(), 1);
        t.wait_until(7 * HOUR).await;
        assert_eq!(t.updater.checked(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn an_update_is_downloaded_and_made_ready() {
        let mut t = Timed::new(UpdateSupport::Installs);
        t.updater.expect_check(found("0.1.90"));
        let update = release("0.1.90");
        let downloading = |percent| UpdateState::Downloading {
            update: update.clone(),
            percent,
        };
        assert_eq!(t.next().await, UpdateState::Checking);
        assert_eq!(t.next().await, downloading(0));
        assert_eq!(t.next().await, downloading(50));
        assert_eq!(t.next().await, UpdateState::Ready(update.clone()));
        assert!(t.updates.shared().staged.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn an_app_that_cannot_install_only_announces() {
        let mut t = Timed::new(UpdateSupport::AnnouncesOnly);
        t.updater.expect_check(found("0.1.90"));
        let available = UpdateState::Available(release("0.1.90"));
        t.wait_for(&available).await;
        t.updates.download();
        t.wait_until(60).await;
        assert_eq!(t.state(), available);
        assert!(t.updater.downloaded().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn with_automatic_downloads_off_the_user_starts_them() {
        let mut t = Timed::new(UpdateSupport::Installs);
        t.settings
            .set(SettingKey::AutomaticUpdates, "false")
            .unwrap();
        t.updater.expect_check(found("0.1.90"));
        t.wait_for(&UpdateState::Available(release("0.1.90"))).await;
        assert!(t.updater.downloaded().is_empty());
        t.updates.download();
        t.wait_for(&UpdateState::Ready(release("0.1.90"))).await;
    }

    #[tokio::test(start_paused = true)]
    async fn two_requests_share_one_check() {
        let mut t = Timed::new(UpdateSupport::Installs);
        let check = t.updater.hold_check();
        t.updates.check_now();
        t.updates.check_now();
        assert_eq!(t.next().await, UpdateState::Checking);
        t.updates.check_now();
        check.send(Ok(None)).unwrap();
        assert!(matches!(t.next().await, UpdateState::Idle { .. }));
        t.wait_until(HOUR).await;
        assert_eq!(t.updater.checked(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_check_the_user_asked_for_shows_that_it_failed() {
        let mut t = Timed::new(UpdateSupport::Installs);
        t.updater.expect_check(Err(offline()));
        assert_eq!(t.next().await, UpdateState::Checking);
        assert_eq!(t.next().await, UpdateState::Idle { checked_at: None });

        t.updater.expect_check(Err(offline()));
        t.updates.check_now();
        t.wait_for(&UpdateState::Failed(offline())).await;

        t.wait_until(2 * HOUR).await;
        assert_eq!(t.updater.checked(), 3, "a failed check is retried sooner");
    }

    #[tokio::test(start_paused = true)]
    async fn a_check_that_the_user_joins_shows_that_it_failed() {
        let mut t = Timed::new(UpdateSupport::Installs);
        let check = t.updater.hold_check();
        assert_eq!(t.next().await, UpdateState::Checking);
        t.updates.check_now();
        check.send(Err(offline())).unwrap();
        assert_eq!(t.next().await, UpdateState::Failed(offline()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_rejected_update_is_always_shown() {
        let mut t = Timed::new(UpdateSupport::Installs);
        t.updater.expect_check(Err(rejected()));
        t.wait_for(&UpdateState::Failed(rejected())).await;

        t.updater.expect_check(found("0.1.90"));
        t.updater.expect_download(Err(rejected()));
        t.wait_for(&UpdateState::Failed(rejected())).await;
        assert!(t.updates.shared().staged.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_download_that_breaks_off_can_be_started_again() {
        let mut t = Timed::new(UpdateSupport::Installs);
        t.updater.expect_check(found("0.1.90"));
        t.updater.expect_download(Err(offline()));
        t.wait_for(&UpdateState::Available(release("0.1.90"))).await;
        t.updates.download();
        t.wait_for(&UpdateState::Ready(release("0.1.90"))).await;
        assert_eq!(t.updater.downloaded(), ["0.1.90", "0.1.90"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_ready_update_gives_way_only_to_one_that_is_ready() {
        let mut t = Timed::new(UpdateSupport::Installs);
        t.updater.expect_check(found("0.1.90"));
        t.wait_for(&UpdateState::Ready(release("0.1.90"))).await;

        t.updater.expect_check(found("0.1.91"));
        let download = t.updater.hold_download();
        t.updates.check_now();
        t.wait_until(60).await;
        assert_eq!(t.updater.downloaded(), ["0.1.90", "0.1.91"]);
        assert_eq!(t.state(), UpdateState::Ready(release("0.1.90")));
        download.send(Ok(())).unwrap();
        assert_eq!(t.next().await, UpdateState::Ready(release("0.1.91")));
    }

    #[tokio::test(start_paused = true)]
    async fn a_release_that_was_taken_back_is_not_installed() {
        let mut t = Timed::new(UpdateSupport::Installs);
        t.updater.expect_check(found("0.1.90"));
        t.wait_for(&UpdateState::Ready(release("0.1.90"))).await;
        t.updates.check_now();
        assert!(matches!(t.next().await, UpdateState::Idle { .. }));
        assert!(t.updates.shared().staged.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn coming_back_after_a_long_sleep_checks_at_once() {
        let t = Timed::new(UpdateSupport::Installs);
        let later = |hours: i64| {
            let millis = Timestamp::now().as_millis() + hours * 60 * 60 * 1000;
            Timestamp::from_millis(millis)
        };
        t.updates.catch_up(later(100));
        t.wait_until(10).await;
        assert_eq!(t.updater.checked(), 0, "the first check is still to come");
        t.wait_until(40).await;
        t.updates.catch_up(later(5));
        t.wait_until(50).await;
        assert_eq!(t.updater.checked(), 1);
        t.updates.catch_up(later(7));
        t.wait_until(60).await;
        assert_eq!(t.updater.checked(), 2);
    }

    #[test]
    fn a_core_without_an_updater_never_looks() {
        let f = Fixture::new();
        f.core.updates().start();
        f.core.updates().check_now();
        assert_eq!(f.core.updates().state(), UpdateState::Off);
        assert!(!f.core.updates().installs());
    }

    #[test]
    fn automatic_downloads_are_on_until_turned_off() {
        let f = Fixture::new();
        assert_eq!(block_on(f.core.updates().automatic()), Ok(true));
        block_on(f.core.updates().set_automatic(false)).unwrap();
        assert_eq!(block_on(f.core.updates().automatic()), Ok(false));
    }

    #[test]
    fn progress_stays_between_nothing_and_all() {
        assert_eq!(percent(0, 1000), 0);
        assert_eq!(percent(999, 1000), 99);
        assert_eq!(percent(2000, 1000), 100);
        assert_eq!(percent(5, 0), 100);
    }
}
