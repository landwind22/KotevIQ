//! The in-process event bus. No broker: a `tokio` broadcast channel carries a notice to the
//! interface, the sync adapter and the alert policies after a commit has succeeded.

use kotev_domain::ids::{EventId, WorkpackId};
use kotev_domain::readiness::Band;
use tokio::sync::broadcast;

/// A fact about something already committed. Notices carry identifiers, never content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// Events were appended. `local` is true when this PC wrote them.
    EventsCommitted { workpack_id: WorkpackId, event_ids: Vec<EventId>, local: bool },
    /// The tender crossed a band or the mandatory gate changed (handler E-01, alerts N-06 and N-07).
    ReadinessChanged { workpack_id: WorkpackId, band: Option<Band>, blocked: bool },
    /// Synced events were refused by the rules (alert N-17).
    EventsRejected { workpack_id: WorkpackId, event_ids: Vec<EventId> },
}

#[derive(Debug, Clone)]
pub struct Bus {
    sender: broadcast::Sender<Notice>,
}

impl Bus {
    pub fn new(capacity: usize) -> Self {
        Self { sender: broadcast::channel(capacity.max(1)).0 }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Notice> {
        self.sender.subscribe()
    }

    /// Publishes to whoever is listening. With no listener the notice is dropped:
    /// the commit already happened, and read models never depend on a notice.
    pub fn publish(&self, notice: Notice) {
        let _ = self.sender.send(notice);
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new(256)
    }
}
