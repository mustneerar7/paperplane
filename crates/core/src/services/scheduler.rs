//! Decides when each account syncs. Gmail pushes changes only to servers, so a desktop app
//! has to ask.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::Inner;
use crate::error::{AuthError, CoreError};
use crate::events::{CoreEvent, EventRecvError};
use crate::model::{AccountId, AccountStatus};
use crate::runtime::blocking;
use crate::services::sync::SyncPorts;

const FOREGROUND_INTERVAL: Duration = Duration::from_secs(60);

const BACKGROUND_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Doubles with every failure in a row, up to the background interval.
const FIRST_RETRY: Duration = Duration::from_secs(10);

pub(crate) struct Scheduler {
    started: AtomicBool,
    loops: Mutex<HashMap<AccountId, AccountLoop>>,
    foreground: watch::Sender<bool>,
    /// Asks for the loops to be matched with the accounts again.
    review: Notify,
}

struct AccountLoop {
    wake: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Drop for AccountLoop {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Scheduler {
    pub(crate) fn new() -> Self {
        Self {
            started: AtomicBool::new(false),
            loops: Mutex::default(),
            foreground: watch::Sender::new(false),
            review: Notify::new(),
        }
    }

    // The tasks hold the ports but never `Inner`: it owns the runtime they run on, and would
    // then never be dropped.
    pub(crate) fn start(self: &Arc<Self>, inner: &Inner) {
        if self.started.swap(true, Ordering::Relaxed) {
            return;
        }
        let (scheduler, ports) = (self.clone(), SyncPorts::new(inner));
        // Subscribed before the accounts are first read, so no change can slip in between.
        let mut events = inner.bus.subscribe();
        inner.runtime.handle().spawn(async move {
            loop {
                scheduler.match_accounts(&ports).await;
                loop {
                    tokio::select! {
                        () = scheduler.review.notified() => break,
                        event = events.recv() => match event {
                            Ok(CoreEvent::AccountsChanged) | Err(EventRecvError::Lagged(_)) => break,
                            Ok(_) => {}
                            Err(EventRecvError::Closed) => return,
                        },
                    }
                }
            }
        });
    }

    /// Gives every active account one running loop, and stops the others.
    async fn match_accounts(&self, ports: &SyncPorts) {
        let accounts = ports.accounts.clone();
        let accounts = match blocking(move || accounts.list()).await {
            Ok(accounts) => accounts,
            Err(error) => {
                tracing::error!(%error, "could not read the accounts to sync");
                return;
            }
        };
        let active: HashSet<AccountId> = accounts
            .into_iter()
            .filter(|a| a.status == AccountStatus::Active)
            .map(|a| a.id)
            .collect();
        let mut loops = self.loops();
        // A loop that ended by itself gets a new start, such as after signing in again.
        loops.retain(|id, running| active.contains(id) && !running.task.is_finished());
        for id in active {
            loops.entry(id).or_insert_with(|| {
                let wake = Arc::new(Notify::new());
                let foreground = self.foreground.subscribe();
                let task = tokio::spawn(run_loop(ports.clone(), id, wake.clone(), foreground));
                AccountLoop { wake, task }
            });
        }
    }

    pub(crate) fn stop(&self, account: AccountId) {
        self.loops().remove(&account);
    }

    /// Restarts the loops that should be running but are not.
    pub(crate) fn review(&self) {
        self.review.notify_one();
    }

    pub(crate) fn refresh(&self) {
        for running in self.loops().values() {
            running.wake.notify_one();
        }
        self.review();
    }

    pub(crate) fn set_foreground(&self, foreground: bool) {
        let changed = self
            .foreground
            .send_if_modified(|current| std::mem::replace(current, foreground) != foreground);
        if changed {
            tracing::debug!(foreground, "sync pace changed");
        }
    }

    fn loops(&self) -> MutexGuard<'_, HashMap<AccountId, AccountLoop>> {
        self.loops.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Syncs one account again and again, until it needs a new sign-in or the task is aborted.
async fn run_loop(
    ports: SyncPorts,
    account: AccountId,
    wake: Arc<Notify>,
    mut foreground: watch::Receiver<bool>,
) {
    let mut failures = 0;
    loop {
        match sync(&ports, account).await {
            Ok(()) => failures = 0,
            Err(
                error @ (CoreError::Auth(AuthError::Expired)
                | CoreError::NotFound(_)
                | CoreError::ProviderNotConfigured(_)),
            ) => {
                tracing::info!(account = account.get(), %error, "stopped syncing");
                return;
            }
            Err(error) => {
                failures += 1;
                tracing::warn!(account = account.get(), %error, failures, "sync failed");
            }
        }

        let ended = Instant::now();
        loop {
            let due = ended + pause(failures, *foreground.borrow_and_update());
            tokio::select! {
                () = sleep_until(due) => break,
                () = wake.notified() => break,
                changed = foreground.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    // Someone is looking again, so a long backoff starts over.
                    if *foreground.borrow() {
                        failures = failures.min(1);
                    }
                }
            }
        }
    }
}

async fn sync(ports: &SyncPorts, account: AccountId) -> Result<(), CoreError> {
    ports.clone().prepare(account).await?.sync().await
}

fn pause(failures: u32, foreground: bool) -> Duration {
    match failures {
        0 if foreground => FOREGROUND_INTERVAL,
        0 => BACKGROUND_INTERVAL,
        _ => FIRST_RETRY
            .saturating_mul(2_u32.saturating_pow(failures - 1))
            .min(BACKGROUND_INTERVAL),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant as StdInstant;

    use futures::executor::block_on;

    use super::*;
    use crate::events::EventReceiver;
    use crate::model::Secret;
    use crate::ports::{AccountRepository, SyncStateRepository};
    use crate::provider::AccessGrant;
    use crate::services::fixture::{Fixture, outcome, signed_in};

    /// One account's loop on tokio's paused clock, which jumps to the next timer whenever
    /// everything else waits.
    struct Timed {
        f: Fixture,
        account: AccountId,
        events: EventReceiver,
        start: Instant,
        wake: Arc<Notify>,
        foreground: watch::Sender<bool>,
        task: JoinHandle<()>,
    }

    impl Timed {
        fn new(f: Fixture, account: AccountId, foreground: bool) -> Self {
            let events = f.core.events();
            let wake = Arc::new(Notify::new());
            let foreground = watch::Sender::new(foreground);
            let ports = SyncPorts::new(&f.core.inner);
            let task = run_loop(ports, account, wake.clone(), foreground.subscribe());
            Self {
                f,
                account,
                events,
                start: Instant::now(),
                wake,
                foreground,
                task: tokio::spawn(task),
            }
        }

        /// The second at which the next pass starts.
        async fn next_pass(&mut self) -> u64 {
            while self.events.recv().await != Ok(CoreEvent::SyncStarted(self.account)) {}
            self.start.elapsed().as_secs()
        }

        async fn passes(&mut self, count: usize) -> Vec<u64> {
            let mut seconds = vec![];
            for _ in 0..count {
                seconds.push(self.next_pass().await);
            }
            seconds
        }

        async fn wait_until(&self, second: u64) {
            sleep_until(self.start + Duration::from_secs(second)).await;
        }
    }

    /// An account that cannot get an access token until the test queues one.
    fn offline(f: &Fixture) -> AccountId {
        let account = f.accounts.insert(&outcome("ada@example.com", "").account);
        let id = account.unwrap().id;
        f.secrets.put(id, &Secret::new("1//refresh")).unwrap();
        id
    }

    fn grant() -> AccessGrant {
        AccessGrant {
            access_token: Secret::new("ya29.a"),
            expires_at: StdInstant::now() + Duration::from_secs(3600),
            refresh_token: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn passes_come_every_minute_in_front_and_every_five_behind() {
        for (foreground, expected) in [(true, [0, 60, 120]), (false, [0, 300, 600])] {
            let f = Fixture::new();
            let account = signed_in(&f);
            let mut timed = Timed::new(f, account, foreground);
            assert_eq!(timed.passes(3).await, expected);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn coming_to_the_front_shortens_the_wait() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let mut timed = Timed::new(f, account, false);
        assert_eq!(timed.next_pass().await, 0);
        timed.wait_until(20).await;
        timed.foreground.send_replace(true);
        assert_eq!(timed.next_pass().await, 60);

        timed.foreground.send_replace(false);
        timed.wait_until(200).await;
        timed.foreground.send_replace(true);
        assert_eq!(
            timed.next_pass().await,
            200,
            "more than a minute has passed"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_refresh_syncs_at_once() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let mut timed = Timed::new(f, account, true);
        assert_eq!(timed.next_pass().await, 0);
        timed.wait_until(20).await;
        timed.wake.notify_one();
        assert_eq!(timed.passes(2).await, [20, 80]);
    }

    #[tokio::test(start_paused = true)]
    async fn failures_back_off_and_a_success_ends_that() {
        let f = Fixture::new();
        let account = offline(&f);
        let mut timed = Timed::new(f, account, true);
        assert_eq!(timed.passes(7).await, [0, 10, 30, 70, 150, 310, 610]);
        timed.wait_until(611).await;
        let state = timed.f.sync_state.get(account).unwrap();
        assert!(state.last_error.is_some());

        timed.f.provider.expect_refresh(Ok(grant()));
        assert_eq!(timed.passes(2).await, [910, 970]);
        let state = timed.f.sync_state.get(account).unwrap();
        assert_eq!(state.last_error, None);
    }

    #[tokio::test(start_paused = true)]
    async fn coming_to_the_front_starts_the_backoff_over() {
        let f = Fixture::new();
        let account = offline(&f);
        let mut timed = Timed::new(f, account, false);
        assert_eq!(timed.passes(5).await.last(), Some(&150));
        timed.wait_until(200).await;
        timed.foreground.send_replace(true);
        assert_eq!(timed.passes(2).await, [200, 220]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_expired_sign_in_ends_the_loop() {
        let f = Fixture::new();
        let account = offline(&f);
        let expired = CoreError::Auth(AuthError::Expired);
        f.provider.expect_refresh(Err(expired.clone()));
        let mut timed = Timed::new(f, account, true);
        (&mut timed.task).await.unwrap();
        let mut seen = vec![];
        while seen.last() != Some(&CoreEvent::SyncFailed(account, expired.clone())) {
            seen.push(timed.events.recv().await.unwrap());
        }
    }

    fn wait_for(events: &mut EventReceiver, expected: &CoreEvent) -> Vec<CoreEvent> {
        let mut seen = vec![];
        while seen.last() != Some(expected) {
            seen.push(block_on(events.recv()).unwrap());
        }
        seen
    }

    fn running(f: &Fixture) -> Vec<AccountId> {
        let loops = f.core.inner.scheduler.loops();
        let running = loops.iter().filter(|(_, l)| !l.task.is_finished());
        running.map(|(id, _)| *id).collect()
    }

    #[test]
    fn only_active_accounts_are_synced() {
        let f = Fixture::new();
        let ada = signed_in(&f);
        let bob = f.accounts.insert(&outcome("bob@example.com", "").account);
        let bob = bob.unwrap().id;
        f.accounts
            .update_status(bob, AccountStatus::NeedsReauth)
            .unwrap();
        let mut events = f.core.events();

        f.core.sync().start();
        f.core.sync().start();
        wait_for(&mut events, &CoreEvent::SyncFinished(ada));
        assert_eq!(running(&f), [ada]);
        f.core.sync().refresh();
        let seen = wait_for(&mut events, &CoreEvent::SyncFinished(ada));
        assert_eq!(
            seen,
            [CoreEvent::SyncStarted(ada), CoreEvent::SyncFinished(ada)]
        );
    }

    #[test]
    fn loops_follow_accounts_signing_in_and_out() {
        let f = Fixture::new();
        let mut events = f.core.events();
        f.core.sync().start();
        assert_eq!(running(&f), []);

        let account = signed_in(&f);
        f.core.inner.bus.emit(CoreEvent::AccountsChanged);
        wait_for(&mut events, &CoreEvent::SyncFinished(account));

        block_on(f.core.accounts().sign_out(account)).unwrap();
        assert_eq!(running(&f), []);
    }

    #[test]
    fn signing_in_again_restarts_a_loop_that_ended() {
        let f = Fixture::new();
        let account = offline(&f);
        let expired = CoreError::Auth(AuthError::Expired);
        f.provider.expect_refresh(Err(expired.clone()));
        let mut events = f.core.events();
        f.core.sync().start();
        wait_for(&mut events, &CoreEvent::SyncFailed(account, expired));
        while !running(&f).is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }

        f.provider.expect_refresh(Ok(grant()));
        f.accounts
            .update_status(account, AccountStatus::Active)
            .unwrap();
        f.core.inner.bus.emit(CoreEvent::AccountsChanged);
        wait_for(&mut events, &CoreEvent::SyncFinished(account));
    }

    #[test]
    fn dropping_core_stops_the_loops() {
        let f = Fixture::new();
        let account = signed_in(&f);
        let mut events = f.core.events();
        f.core.sync().start();
        wait_for(&mut events, &CoreEvent::SyncFinished(account));
        let mail = Arc::downgrade(&f.mail);
        drop(f);
        assert!(mail.upgrade().is_none(), "a loop still holds the ports");
    }
}
