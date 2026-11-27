//! Deadline reminders, as pure functions of the tender state, the organisation policy and the
//! clock (N-01, N-03, N-04, N-19; FR-30 to FR-32, FR-89, FR-90, FR-99).
//!
//! Nothing here reads a clock, a file or a network. The current time is always an argument,
//! so every rule can be tested at any instant, across any daylight-saving change.
//!
//! - [`plan`] turns a tender into the notifications it should have, and works out which stored
//!   rows to cancel and which to create when something changes (handler E-02).
//! - [`quiet`] holds SMS back from 21:00 to 07:00 in the recipient's zone.
//! - [`due`] picks the rows to send now and marks the ones a sleeping PC missed (handler E-10).
//! - [`delivery`] decides what happens after a failed attempt, and when a standby PC steps in.
//! - [`countdown`] writes the Authority Desk countdown line (N-04, FR-89).
//! - [`clock`] flags a PC clock that is more than two minutes off (N-19).

pub mod clock;
pub mod countdown;
pub mod delivery;
pub mod due;
pub mod plan;
pub mod quiet;

use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ZonedDateTime};
use kotev_domain::time::{Deadline, TzName, UtcMillis};

pub(crate) const MINUTE_MS: i64 = 60_000;
pub(crate) const HOUR_MS: i64 = 60 * MINUTE_MS;
pub(crate) const DAY_MS: i64 = 24 * HOUR_MS;

pub(crate) fn zone(tz: &TzName) -> TimeZone {
    // `TzName::parse` already proved the name resolves in this process's zone database.
    TimeZone::get(tz.as_str()).unwrap_or(TimeZone::UTC)
}

pub(crate) fn zoned(at: UtcMillis, tz: &TzName) -> ZonedDateTime {
    // `UtcMillis::new` already proved the value is a valid timestamp.
    Timestamp::from_millisecond(at.get()).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned_datetime(zone(tz))
}

pub(crate) fn millis(at: &ZonedDateTime) -> Option<UtcMillis> {
    UtcMillis::new(at.timestamp().as_millisecond()).ok()
}

/// `at` moved `days` calendar days earlier in `tz`, keeping the wall-clock time.
///
/// A calendar day is 23 or 25 hours long across a daylight-saving change, so the result keeps
/// the local time of day instead of drifting by an hour. `None` only outside the supported range.
pub(crate) fn days_before(at: UtcMillis, tz: &TzName, days: i64) -> Option<UtcMillis> {
    let span = Span::new().try_days(days).ok()?;
    millis(&zoned(at, tz).checked_sub(span).ok()?)
}

/// The instant `hour`:00 on `at`'s local date in `tz`, or on the next date when `next_day`.
pub(crate) fn local_hour(at: UtcMillis, tz: &TzName, hour: i8, next_day: bool) -> Option<UtcMillis> {
    let mut date = zoned(at, tz).date();
    if next_day {
        date = date.tomorrow().ok()?;
    }
    millis(&date.at(hour, 0, 0, 0).to_zoned_datetime(zone(tz)).ok()?)
}

/// Whether `at` falls in the deadline's final calendar day: at or after the same wall-clock
/// time one day earlier, in the tender's zone.
pub(crate) fn in_final_day(at: UtcMillis, deadline: &Deadline) -> bool {
    days_before(deadline.at, &deadline.tz, 1).is_some_and(|start| at >= start)
}
