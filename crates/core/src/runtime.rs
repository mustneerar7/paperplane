//! The tokio runtime that core owns, and the executor-neutral task handle it returns.
//!
//! GPUI runs its own executor, while reqwest and the Gmail stack need tokio. Core owns one
//! runtime so tokio stays out of the UI crate, and results come back through a
//! `futures` oneshot channel that any executor can await.
//!
//! Never call `block_on` in UI code paths; `app` may use it only before the window opens.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use futures::channel::oneshot;
use tokio::runtime::{Builder, Handle, Runtime};

use crate::error::{CoreError, CoreResult};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct CoreRuntime {
    runtime: Option<Runtime>,
    handle: Handle,
}

impl CoreRuntime {
    /// Builds a runtime with 2 worker threads named `paperplane-core`.
    pub fn new() -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("paperplane-core")
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        Ok(Self {
            runtime: Some(runtime),
            handle,
        })
    }

    pub fn spawn<F, T>(&self, fut: F) -> CoreTask<T>
    where
        F: Future<Output = CoreResult<T>> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        self.handle.spawn(async move {
            let _ = tx.send(fut.await);
        });
        CoreTask { rx }
    }

    /// Runs a blocking closure, such as a Diesel call, on the runtime's blocking pool.
    pub fn spawn_blocking<F, T>(&self, f: F) -> CoreTask<T>
    where
        F: FnOnce() -> CoreResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        self.handle.spawn_blocking(move || {
            let _ = tx.send(f());
        });
        CoreTask { rx }
    }
}

impl Drop for CoreRuntime {
    fn drop(&mut self) {
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        if Handle::try_current().is_ok() {
            // Waiting inside an async context makes tokio panic, so stop without waiting.
            tracing::warn!("core runtime dropped inside an async context; not waiting for tasks");
            runtime.shutdown_background();
        } else {
            runtime.shutdown_timeout(SHUTDOWN_TIMEOUT);
            // On macOS this is the app's last log line: AppKit exits the process right after.
            tracing::info!("core stopped");
        }
    }
}

/// The result of work spawned on [`CoreRuntime`], awaitable on any executor.
///
/// Resolves to [`CoreError::Cancelled`] if the work was dropped before it finished,
/// for example because the runtime shut down.
#[derive(Debug)]
#[must_use = "the result is lost unless the task is awaited"]
pub struct CoreTask<T> {
    rx: oneshot::Receiver<CoreResult<T>>,
}

impl<T> Future for CoreTask<T> {
    type Output = CoreResult<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.rx)
            .poll(cx)
            .map(|received| received.unwrap_or(Err(CoreError::Cancelled)))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Instant;

    use futures::executor::block_on;

    use super::*;

    // Tasks are awaited with `futures`' executor, not tokio, to prove executor neutrality.

    #[test]
    fn spawn_delivers_value() {
        let rt = CoreRuntime::new().unwrap();
        assert_eq!(block_on(rt.spawn(async { Ok(42) })), Ok(42));
    }

    #[test]
    fn spawn_blocking_delivers_value_on_core_thread() {
        let rt = CoreRuntime::new().unwrap();
        let name =
            block_on(rt.spawn_blocking(|| Ok(std::thread::current().name().map(str::to_owned))));
        assert_eq!(name, Ok(Some("paperplane-core".to_owned())));
    }

    #[test]
    fn task_error_passes_through() {
        let rt = CoreRuntime::new().unwrap();
        let result: CoreResult<()> = block_on(rt.spawn(async { Err(CoreError::NotFound("x")) }));
        assert_eq!(result, Err(CoreError::NotFound("x")));
    }

    #[test]
    fn dropped_task_yields_cancelled() {
        let rt = CoreRuntime::new().unwrap();
        let task = rt.spawn(std::future::pending::<CoreResult<()>>());
        drop(rt);
        assert_eq!(block_on(task), Err(CoreError::Cancelled));
    }

    #[test]
    fn panicking_task_yields_cancelled() {
        let rt = CoreRuntime::new().unwrap();
        let task = rt.spawn_blocking::<_, ()>(|| panic!("expected test panic"));
        assert_eq!(block_on(task), Err(CoreError::Cancelled));
    }

    #[test]
    fn shutdown_finishes_within_timeout() {
        let rt = CoreRuntime::new().unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let _stuck = rt.spawn_blocking(move || {
            let _ = started_tx.send(());
            std::thread::sleep(Duration::from_secs(30));
            Ok(())
        });
        // Make sure the blocking task is running, so shutdown really has to wait for it.
        started_rx.recv().unwrap();

        let start = Instant::now();
        drop(rt);
        let elapsed = start.elapsed();
        assert!(
            elapsed < SHUTDOWN_TIMEOUT + Duration::from_secs(1),
            "shutdown took {elapsed:?}"
        );
    }

    #[test]
    fn drop_inside_async_context_does_not_panic() {
        let outer = CoreRuntime::new().unwrap();
        let inner = CoreRuntime::new().unwrap();
        let dropped = block_on(outer.spawn(async move {
            drop(inner);
            Ok(())
        }));
        assert_eq!(dropped, Ok(()));
    }
}
