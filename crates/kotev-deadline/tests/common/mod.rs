#![allow(dead_code, reason = "each test file uses a different subset of these helpers")]

use std::collections::BTreeSet;

use kotev_deadline::plan::{Audience, NotificationRow, Recipient, Slot};
use kotev_deadline::schedule::{DueRow, Tick, tick};
use kotev_domain::event::{DeadlineConfirmed, EventBody};
use kotev_domain::ids::NotificationId;
use kotev_domain::notification::{DeliveryStep, NotificationStatus};
use kotev_domain::state::TenderState;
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
    Audience { authority: Recipient { key_id: world.authority, tz: tz(zone) }, bid_managers: Vec::new() }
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
    /// Applies a tick the way the store does: cancels and escalates through the state machine,
    /// from the status as it stands at `now`, and inserts new rows as scheduled.
    pub(crate) fn apply(&mut self, tick: &Tick, now: UtcMillis) {
        for row in &mut self.rows {
            let step = if tick.cancel.contains(&row.notification_id) {
                DeliveryStep::Cancel
            } else if tick.escalate.contains(&row.notification_id) {
                DeliveryStep::Escalate
            } else {
                continue;
            };
            row.status = row.status.as_of(now).after(step).expect("only open rows are cancelled or escalated");
        }
        for new in &tick.create {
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

    /// One scheduler tick at `now`: applies what it changes and returns the rows to send. Like
    /// the scheduler, it ticks again at once when it created rows.
    pub(crate) fn tick(&mut self, state: &TenderState, audience: &Audience, sms: bool, now: UtcMillis) -> Vec<DueRow> {
        let first = tick(&self.rows, state, audience, sms, now);
        self.apply(&first, now);
        if first.create.is_empty() {
            return first.send;
        }
        let second = tick(&self.rows, state, audience, sms, now);
        self.apply(&second, now);
        assert!(second.create.is_empty(), "a tick right after another created rows again: {second:?}");
        second.send
    }

    pub(crate) fn row(&self, notification_id: NotificationId) -> NotificationRow {
        *self.rows.iter().find(|r| r.notification_id == notification_id).expect("a row of this table")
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
