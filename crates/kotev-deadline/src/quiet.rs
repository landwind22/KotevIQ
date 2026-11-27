//! Quiet hours: no SMS between 21:00 and 07:00 in the recipient's zone, except in the final
//! 24 hours before the deadline (delivery rules).
//!
//! A quiet-hour SMS is **deferred to 07:00**, not dropped. Every SMS slot also has an email and
//! a push copy that go out on time, so the SMS is the extra layer that reaches a phone in a
//! pocket. Dropping it would remove that layer from the slot altogether, and a missed deadline
//! is the worst outcome this product can cause. Deferral cannot land the SMS after the deadline:
//! quiet hours apply only before the final day, and a deferral never spans more than one night.

use kotev_domain::time::{Deadline, TzName, UtcMillis};

use crate::{in_final_day, local_hour, zoned};

/// The first quiet hour, 21:00 local. 21:00:00 itself is quiet.
pub const QUIET_FROM_HOUR: i8 = 21;
/// The end of quiet hours, 07:00 local. 07:00:00 itself is not quiet.
pub const QUIET_UNTIL_HOUR: i8 = 7;

/// The earliest instant at or after `at` when an SMS may reach a recipient in `recipient_tz`.
///
/// Returns `at` unchanged outside quiet hours and inside the deadline's final day. Inside quiet
/// hours it returns the next 07:00 in the recipient's zone. The final day starts at the same
/// wall-clock time one calendar day before the deadline, in the tender's zone, so the D-1
/// reminder is always exempt whatever a daylight-saving change does to the length of that day.
pub fn sms_time(at: UtcMillis, recipient_tz: &TzName, deadline: &Deadline) -> UtcMillis {
    if in_final_day(at, deadline) {
        return at;
    }
    let hour = zoned(at, recipient_tz).hour();
    let resume = if hour >= QUIET_FROM_HOUR {
        local_hour(at, recipient_tz, QUIET_UNTIL_HOUR, true)
    } else if hour < QUIET_UNTIL_HOUR {
        local_hour(at, recipient_tz, QUIET_UNTIL_HOUR, false)
    } else {
        None
    };
    resume.unwrap_or(at)
}
