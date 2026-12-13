//! The event enum and the broadcast bus that tells listeners when data changed.
//!
//! Services emit an event only after the database write succeeds. Receiving works on any
//! executor, so GPUI tasks can await [`EventReceiver::recv`] directly.

use tokio::sync::broadcast;

/// How many events a slow subscriber may fall behind before it gets [`EventRecvError::Lagged`].
const CAPACITY: usize = 256;

/// Something in core changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreEvent {
    CounterChanged(i64),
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
