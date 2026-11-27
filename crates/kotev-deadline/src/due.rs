//! What to send now (handler E-10). The scheduler wakes at the earliest `scheduled_at`, on a
//! one-minute tick and on resume from sleep, and asks this module which rows are due.

use kotev_domain::ids::NotificationId;
use kotev_domain::notification::NotificationStatus;
use kotev_domain::state::TenderState;
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;
use serde::{Deserialize, Serialize};

use crate::MINUTE_MS;
use crate::plan::{Audience, NotificationRow, active_deadline};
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
    /// Rows whose deadline passed before they could be sent. Cancel them, because a reminder
    /// after the deadline tells nobody anything they can act on.
    pub expired: Vec<NotificationId>,
}

/// The scheduled rows of one tender that are due at `now`.
///
/// Nothing is due unless the Authority has confirmed the deadline and the tender is not yet
/// submitted. A row goes only to a recipient the audience still includes. An SMS that comes due
/// during the recipient's quiet hours, because the PC slept through its time, waits for 07:00.
/// Rows of another tender are ignored.
pub fn due(rows: &[NotificationRow], state: &TenderState, audience: &Audience, now: UtcMillis) -> Due {
    let mut out = Due::default();
    let (Some(tender), Some(deadline)) = (state.tender.as_ref(), active_deadline(state)) else {
        return out;
    };
    let mut ready: Vec<&NotificationRow> = rows
        .iter()
        .filter(|row| row.slot.tender_id == tender.tender_id)
        .filter(|row| row.status == NotificationStatus::Scheduled && row.slot.scheduled_at <= now)
        .collect();
    ready.sort_by_key(|row| row.slot);
    for row in ready {
        if now >= deadline.at {
            out.expired.push(row.notification_id);
            continue;
        }
        let Some(recipient) = audience.get(row.slot.recipient) else {
            continue;
        };
        if row.slot.channel == Channel::Sms && sms_time(now, &recipient.tz, deadline) > now {
            continue;
        }
        let late = now.get() - row.slot.scheduled_at.get() > LATE_AFTER_MS;
        out.send.push(DueRow { notification_id: row.notification_id, late });
    }
    out
}
