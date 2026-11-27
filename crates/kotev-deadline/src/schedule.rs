//! The scheduler tick (handlers E-02 and E-10). The scheduler calls [`tick`] when it wakes at
//! the earliest `scheduled_at`, on its one-minute tick, on resume from sleep and when a
//! deadline is confirmed or moved. One call moves the stored rows to the plan and picks the rows
//! to send, so no caller can run one without the other.

use std::collections::{BTreeMap, BTreeSet};

use kotev_domain::ids::{KeyId, NotificationId};
use kotev_domain::notification::NotificationStatus;
use kotev_domain::state::TenderState;
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

use crate::MINUTE_MS;
use crate::plan::{Audience, NewRow, NotificationRow, Reminder, Slot, active_deadline, plan};
use crate::quiet::sms_time;

/// A row first sent more than this long after its time is marked late. The scheduler wakes at
/// the exact time and the one-minute tick is only a safety net, so a send two ticks behind
/// means the PC was asleep or the app was not running.
pub const LATE_AFTER_MS: i64 = 2 * MINUTE_MS;

/// A row to claim and send now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueRow {
    pub notification_id: NotificationId,
    /// Sent with a "late" note and logged as late (UC-02, E-10).
    pub late: bool,
}

/// What one tick changes. Apply `cancel`, `escalate` and `create` in one transaction, then claim
/// and send each row of `send`. A created row whose time has passed is in the next tick's
/// `send`, so tick again at once when anything was created.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tick {
    /// Rows to switch to `cancelled`, together with their staged copies outside the app.
    pub cancel: Vec<NotificationId>,
    /// Rows to switch to `escalated`, which the Authority Desk shows.
    pub escalate: Vec<NotificationId>,
    pub create: Vec<NewRow>,
    /// Rows to claim and send now, earliest slot first.
    pub send: Vec<DueRow>,
}

impl Tick {
    pub fn is_empty(&self) -> bool {
        self.cancel.is_empty() && self.escalate.is_empty() && self.create.is_empty() && self.send.is_empty()
    }
}

type Group = (Reminder, Channel, KeyId);

fn group(slot: &Slot) -> Group {
    (slot.reminder, slot.channel, slot.recipient)
}

/// The tick for one tender at `now`: which stored rows to cancel, escalate and send, and which
/// rows to create.
///
/// Every stored status is read through [`NotificationStatus::as_of`], so the decision rests only
/// on the rows, the plan and the clock. A row belongs to the plan when its slot is planned now,
/// and a slot names the deadline it was planned for.
///
/// - A row outside the plan that has not gone out is cancelled: the deadline moved, the
///   recipient left the audience, SMS was switched off or the tender was submitted. Rows that
///   are sending, sent, delivered, escalated or cancelled are never touched.
/// - A scheduled row is due at its time and a failed one at its retry time. Of the rows of one
///   reminder, channel and recipient whose time has come, only the newest is sent and the older
///   ones are cancelled, so a PC that slept for a week sends one late reminder, not every one it
///   missed.
/// - A row that cannot go out before the deadline is escalated if it was tried, so a person
///   sees it, and cancelled if it never was.
/// - An SMS that comes due during the recipient's quiet hours, because the PC slept through its
///   time, waits for 07:00; a retry that runs on time is part of the same send and does not.
/// - Before the deadline, a planned slot gets a new row if no live row fills it and its time is
///   after `now`. A reminder whose time passed before it was planned is not created, so
///   switching SMS on after D-7 does not send the D-14 and D-7 texts as stale noise. Except when
///   that would leave a reminder, channel and recipient with no row at all for the current
///   deadline: then its newest slot gets a row, sent at once and marked late. A deadline
///   confirmed, or moved to today, inside its last reminder window is when the Authority most
///   needs it.
///
/// `rows` must hold every row of the tender, cancelled ones included, so a slot planned again
/// after its row was cancelled gets a fresh [`NewRow::generation`]. Rows of other tenders are
/// ignored. A second tick with nothing new to do returns nothing, so E-02 and E-10 are safe to
/// repeat after a crash.
pub fn tick(
    rows: &[NotificationRow],
    state: &TenderState,
    audience: &Audience,
    sms_enabled: bool,
    now: UtcMillis,
) -> Tick {
    let mut out = Tick::default();
    let Some(tender) = state.tender.as_ref() else {
        return out;
    };
    let planned = plan(state, audience, sms_enabled);
    let mut rows: Vec<(&NotificationRow, NotificationStatus)> = rows
        .iter()
        .filter(|row| row.slot.tender_id == tender.tender_id)
        .map(|row| (row, row.status.as_of(now)))
        .collect();
    rows.sort_by_key(|(row, _)| row.slot);
    let (current, outside): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(row, _)| planned.contains(&row.slot));
    for (row, status) in &outside {
        if matches!(status, NotificationStatus::Scheduled | NotificationStatus::Failed { .. }) {
            out.cancel.push(row.notification_id);
        }
    }
    let Some(deadline) = active_deadline(state) else {
        return out;
    };

    // Rows are sorted by time, so each group keeps its newest.
    let newest: BTreeMap<Group, UtcMillis> = current
        .iter()
        .filter(|(row, status)| *status != NotificationStatus::Cancelled && row.slot.scheduled_at <= now)
        .map(|(row, _)| (group(&row.slot), row.slot.scheduled_at))
        .collect();
    for (row, status) in &current {
        let (due_at, retry) = match *status {
            NotificationStatus::Scheduled => (row.slot.scheduled_at, false),
            NotificationStatus::Failed { retry_at } => (retry_at, true),
            _ => continue,
        };
        if newest.get(&group(&row.slot)).is_some_and(|at| row.slot.scheduled_at < *at) {
            out.cancel.push(row.notification_id);
        } else if due_at.max(now) >= deadline.at {
            if retry { out.escalate.push(row.notification_id) } else { out.cancel.push(row.notification_id) }
        } else if due_at <= now {
            let Some(recipient) = audience.get(row.slot.recipient) else { continue };
            let late = now.get() - due_at.get() > LATE_AFTER_MS;
            let same_send = retry && !late;
            if row.slot.channel == Channel::Sms && !same_send && sms_time(now, &recipient.tz, deadline) > now {
                continue;
            }
            out.send.push(DueRow { notification_id: row.notification_id, late });
        }
    }
    if now >= deadline.at {
        return out;
    }

    let live: BTreeSet<Slot> = current
        .iter()
        .filter(|(_, status)| *status != NotificationStatus::Cancelled)
        .map(|(row, _)| row.slot)
        .collect();
    let reminded: BTreeSet<Group> = live.iter().map(group).collect();
    // Slots sort by time first, so each group keeps its newest.
    let last: BTreeMap<Group, Slot> = planned.iter().map(|slot| (group(slot), *slot)).collect();
    for slot in &planned {
        let catch_up = !reminded.contains(&group(slot)) && last.get(&group(slot)) == Some(slot);
        if live.contains(slot) || (slot.scheduled_at <= now && !catch_up) {
            continue;
        }
        let generation = current
            .iter()
            .filter(|(row, _)| row.slot == *slot)
            .map(|(row, _)| row.generation.saturating_add(1))
            .max()
            .unwrap_or(0);
        out.create.push(NewRow { slot: *slot, generation });
    }
    out
}
