#![allow(dead_code, reason = "each test file uses a different subset of these helpers")]

use std::collections::BTreeSet;

use kotev_deadline::plan::{Audience, NotificationRow, Recipient, Replan, Slot};
use kotev_domain::event::{DeadlineConfirmed, EventBody};
use kotev_domain::ids::NotificationId;
use kotev_domain::notification::{DeliveryStep, NotificationStatus};
use kotev_domain::tender::Channel;
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, text, tz};

/// A created tender whose Authority confirmed `deadline`.
pub(crate) fn confirmed(deadline: Deadline) -> World {
    let mut world = World::new();
    world.create_tender();
    let body =
        EventBody::DeadlineConfirmed(DeadlineConfirmed { deadline, submission_method: text("electronicSubmission") });
    world.write(world.authority, body);
    world
}

/// The Authority alone, in `zone`.
pub(crate) fn authority_in(world: &World, zone: &str) -> Audience {
    Audience { authority: Recipient { key_id: world.authority, tz: tz(zone) }, bid_manager: None }
}

pub(crate) fn times(slots: &BTreeSet<Slot>, channel: Channel) -> Vec<UtcMillis> {
    slots.iter().filter(|s| s.channel == channel).map(|s| s.scheduled_at).collect()
}

/// The notification table of one tender, as the store would keep it.
#[derive(Debug, Default)]
pub(crate) struct Table {
    pub(crate) rows: Vec<NotificationRow>,
    next_id: u64,
}

impl Table {
    /// Applies a replan the way the store does: cancels through the state machine, inserts as scheduled.
    pub(crate) fn apply(&mut self, replan: &Replan) {
        for row in &mut self.rows {
            if replan.cancel.contains(&row.notification_id) {
                row.status = row.status.after(DeliveryStep::Cancel).expect("only pending rows are cancelled");
            }
        }
        for new in &replan.create {
            self.next_id += 1;
            assert!(
                self.rows.iter().all(|r| r.dedupe_key() != new.dedupe_key()),
                "dedupe_key is unique: {}",
                new.dedupe_key()
            );
            self.rows.push(NotificationRow {
                notification_id: id(5_000 + self.next_id),
                slot: new.slot,
                generation: new.generation,
                status: NotificationStatus::Scheduled,
            });
        }
    }

    pub(crate) fn set_status(&mut self, notification_id: NotificationId, status: NotificationStatus) {
        for row in &mut self.rows {
            if row.notification_id == notification_id {
                row.status = status;
            }
        }
    }

    pub(crate) fn with_status(&self, status: NotificationStatus) -> Vec<&NotificationRow> {
        self.rows.iter().filter(|r| r.status == status).collect()
    }
}
