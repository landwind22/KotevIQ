//! What to send now (handler E-10). The scheduler wakes at the earliest `scheduled_at`, on a
//! one-minute tick and on resume from sleep, and asks this module which rows are due.

use std::collections::BTreeMap;

use kotev_domain::ids::{KeyId, NotificationId};
use kotev_domain::notification::NotificationStatus;
use kotev_domain::state::TenderState;
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

use crate::MINUTE_MS;
use crate::plan::{Audience, NotificationRow, Reminder, active_deadline};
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Due {
    /// Rows to send now, earliest slot first.
    pub send: Vec<DueRow>,
    /// Rows to cancel instead of sending. Either the deadline passed before they could be sent,
    /// and a reminder after the deadline tells nobody anything they can act on; or a newer
    /// reminder of the same kind to the same recipient on the same channel has come due, and
    /// the old one would only repeat it with older figures. A row left uncancelled here is
    /// returned here again, never in `send`.
    pub expired: Vec<NotificationId>,
}

/// The rows of one tender to send or expire at `now`.
///
/// Every stored status is read through [`NotificationStatus::as_of`], so the decision rests
/// only on the rows and the clock. A scheduled row is due at its time; a failed row at its
/// retry time; a claim older than the lease is a scheduled row again, because the process that
/// made it stopped. Nothing is due unless the Authority has confirmed the deadline and the
/// tender is not yet submitted.
///
/// Of the rows whose time has come for one reminder, channel and recipient, only the newest is
/// sent, so a PC that slept for a week sends one late reminder, not every one it missed. A row
/// goes only to a recipient the audience still includes. An SMS that comes due during the
/// recipient's quiet hours, because the PC slept through its time, waits for 07:00; a retry
/// that runs on time is part of the same send and does not. Rows of another tender are ignored.
pub fn due(rows: &[NotificationRow], state: &TenderState, audience: &Audience, now: UtcMillis) -> Due {
    let mut out = Due::default();
    let (Some(tender), Some(deadline)) = (state.tender.as_ref(), active_deadline(state)) else {
        return out;
    };
    let rows: Vec<(&NotificationRow, NotificationStatus)> = rows
        .iter()
        .filter(|row| row.slot.tender_id == tender.tender_id)
        .map(|row| (row, row.status.as_of(now)))
        .collect();
    let group = |row: &NotificationRow| (row.slot.reminder, row.slot.channel, row.slot.recipient);
    let mut newest: BTreeMap<(Reminder, Channel, KeyId), UtcMillis> = BTreeMap::new();
    for (row, status) in &rows {
        if *status != NotificationStatus::Cancelled && row.slot.scheduled_at <= now {
            let at = newest.entry(group(row)).or_insert(row.slot.scheduled_at);
            *at = (*at).max(row.slot.scheduled_at);
        }
    }
    let mut ready: Vec<(&NotificationRow, UtcMillis, bool)> = rows
        .iter()
        .filter_map(|(row, status)| match status {
            NotificationStatus::Scheduled => Some((*row, row.slot.scheduled_at, false)),
            NotificationStatus::Failed { retry_at } => Some((*row, *retry_at, true)),
            _ => None,
        })
        .collect();
    ready.sort_by_key(|(row, _, _)| row.slot);
    for (row, due_at, retry) in ready {
        if now >= deadline.at {
            out.expired.push(row.notification_id);
            continue;
        }
        if due_at > now {
            continue;
        }
        if newest.get(&group(row)).is_some_and(|at| row.slot.scheduled_at < *at) {
            out.expired.push(row.notification_id);
            continue;
        }
        let Some(recipient) = audience.get(row.slot.recipient) else {
            continue;
        };
        let late = now.get() - due_at.get() > LATE_AFTER_MS;
        let same_send = retry && !late;
        if row.slot.channel == Channel::Sms && !same_send && sms_time(now, &recipient.tz, deadline) > now {
            continue;
        }
        out.send.push(DueRow { notification_id: row.notification_id, late });
    }
    out
}
