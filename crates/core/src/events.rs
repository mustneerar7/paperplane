//! The event enum and the broadcast bus that tells listeners when data changed.
//!
//! Services emit an event only after the database write succeeds. Receiving works on any
//! executor, so GPUI tasks can await [`EventReceiver::recv`] directly.

use tokio::sync::broadcast;

use crate::error::CoreError;
use crate::model::{AccountId, AccountStatus};

/// How many events a slow subscriber may fall behind before it gets [`EventRecvError::Lagged`].
const CAPACITY: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreEvent {
    CounterChanged(i64),
    AccountsChanged,
    AccountStatusChanged(AccountId, AccountStatus),
    /// Labels, threads or messages of the account changed.
    MailChanged(AccountId),
    /// A signature was added, changed or deleted, or became a default.
    SignaturesChanged,
    /// A draft was saved or deleted.
    DraftsChanged,
    SyncStarted(AccountId),
    /// How many of the messages a full sync covers are stored so far.
    SyncProgress {
        account: AccountId,
        done: usize,
        total: usize,
    },
    /// The account is up to date. Every `SyncStarted` ends in this or in `SyncFailed`, unless
    /// the account is signed out first.
    SyncFinished(AccountId),
    SyncFailed(AccountId, CoreError),
}

/// Broadcasts [`CoreEvent`]s to any number of subscribers.
#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<CoreEvent>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(CAPACITY);
        Self { tx }
    }

    pub fn subscribe(&self) -> EventReceiver {
        EventReceiver {
            rx: self.tx.subscribe(),
        }
    }

    pub fn emit(&self, event: CoreEvent) {
        tracing::trace!(?event, "emit");
        // The only error is "no receivers", which is not a failure.
        let _ = self.tx.send(event);
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

/// One subscription to the [`EventBus`].
#[derive(Debug)]
pub struct EventReceiver {
    rx: broadcast::Receiver<CoreEvent>,
}

impl EventReceiver {
    /// Waits for the next event.
    ///
    /// On [`EventRecvError::Lagged`] the subscriber missed events and should reload
    /// everything from core, then keep receiving; it is never a reason to crash.
    pub async fn recv(&mut self) -> Result<CoreEvent, EventRecvError> {
        self.rx.recv().await.map_err(|e| match e {
            broadcast::error::RecvError::Lagged(missed) => EventRecvError::Lagged(missed),
            broadcast::error::RecvError::Closed => EventRecvError::Closed,
        })
    }
}

/// Why [`EventReceiver::recv`] returned no event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EventRecvError {
    #[error("event subscriber lagged and missed {0} events")]
    Lagged(u64),

    #[error("event bus closed")]
    Closed,
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;

    #[test]
    fn emit_without_subscribers_is_fine() {
        EventBus::new().emit(CoreEvent::CounterChanged(1));
    }

    #[test]
    fn two_subscribers_both_receive_one_emit() {
        let bus = EventBus::new();
        let (mut a, mut b) = (bus.subscribe(), bus.subscribe());
        bus.emit(CoreEvent::CounterChanged(7));
        assert_eq!(block_on(a.recv()), Ok(CoreEvent::CounterChanged(7)));
        assert_eq!(block_on(b.recv()), Ok(CoreEvent::CounterChanged(7)));
    }

    #[test]
    fn slow_subscriber_gets_lagged_then_continues() {
        let bus = EventBus::new();
        let mut slow = bus.subscribe();
        let sent = CAPACITY as i64 + 44;
        for i in 0..sent {
            bus.emit(CoreEvent::CounterChanged(i));
        }
        assert_eq!(block_on(slow.recv()), Err(EventRecvError::Lagged(44)));
        // After the lag it resumes with the oldest event still held.
        assert_eq!(block_on(slow.recv()), Ok(CoreEvent::CounterChanged(44)));
    }

    #[test]
    fn dropped_bus_closes_receivers() {
        let bus = EventBus::new();
        let mut rx = bus.subscribe();
        drop(bus);
        assert_eq!(block_on(rx.recv()), Err(EventRecvError::Closed));
    }
}
