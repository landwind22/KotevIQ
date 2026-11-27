//! The PC clock check (N-19). Every reminder is computed from this PC's clock, so a clock that
//! is wrong by minutes sends every reminder wrong by the same minutes.

use kotev_domain::time::UtcMillis;
use serde::Serialize;

use crate::MINUTE_MS;

/// The PC clock may be this far off network time before N-19 fires. Exactly two minutes is fine.
pub const MAX_CLOCK_OFFSET_MS: i64 = 2 * MINUTE_MS;

/// The PC clock is off by more than [`MAX_CLOCK_OFFSET_MS`]: raise N-19 for this user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ClockWrong {
    /// The PC clock minus the reference, in milliseconds. Positive when the PC is ahead.
    pub offset_ms: i64,
}

/// Compares the PC clock with a reference time, such as an NTP or HTTPS `Date` reading taken
/// at the same moment.
pub fn check_clock(pc_now: UtcMillis, reference_now: UtcMillis) -> Option<ClockWrong> {
    let offset_ms = pc_now.get() - reference_now.get();
    (offset_ms.unsigned_abs() > MAX_CLOCK_OFFSET_MS.unsigned_abs()).then_some(ClockWrong { offset_ms })
}
