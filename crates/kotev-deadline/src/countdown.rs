//! The one-line countdown on the Authority Desk home screen (N-04, FR-89).

use std::fmt;

use jiff::fmt::strtime;
use kotev_domain::time::{Deadline, TzName, UtcMillis};
use serde::Serialize;

use crate::{DAY_MS, HOUR_MS, zoned};

const SHOWN_AS: &str = "%a %-d %b %Y, %H:%M %Z";

/// Time left to a deadline, and the deadline written in the tender's and the user's zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Countdown {
    /// Whole days left, counted in elapsed time. Zero once closed.
    pub days: i64,
    /// Whole hours left after the days. Zero once closed.
    pub hours: i64,
    pub closed: bool,
    /// For example "Wed 10 Mar 2027, 16:00 WAT".
    pub in_tender_zone: String,
    pub in_user_zone: String,
}

/// The countdown at `now` for a user whose PC is set to `user_tz`.
pub fn countdown(deadline: &Deadline, user_tz: &TzName, now: UtcMillis) -> Countdown {
    let left = deadline.at.get() - now.get();
    let closed = left <= 0;
    let left = left.max(0);
    Countdown {
        days: left / DAY_MS,
        hours: left % DAY_MS / HOUR_MS,
        closed,
        in_tender_zone: shown(deadline.at, &deadline.tz),
        in_user_zone: shown(deadline.at, user_tz),
    }
}

fn shown(at: UtcMillis, tz: &TzName) -> String {
    // The format is a constant that every zone can fill, so the fallback is never reached.
    strtime::format(SHOWN_AS, &zoned(at, tz)).unwrap_or_else(|_| tz.to_string())
}

fn plural(n: i64, unit: &str) -> String {
    if n == 1 { format!("1 {unit}") } else { format!("{n} {unit}s") }
}

impl fmt::Display for Countdown {
    /// "3 days 5 hours left. Closes Wed 10 Mar 2027, 16:00 WAT (Wed 10 Mar 2027, 15:00 GMT your time)."
    /// The user's time is left out when it reads the same as the tender's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.closed {
            write!(f, "Closed {}.", self.in_tender_zone)?;
            return Ok(());
        }
        match (self.days, self.hours) {
            (0, 0) => f.write_str("Less than 1 hour left.")?,
            (0, hours) => write!(f, "{} left.", plural(hours, "hour"))?,
            (days, hours) => write!(f, "{} {} left.", plural(days, "day"), plural(hours, "hour"))?,
        }
        write!(f, " Closes {}", self.in_tender_zone)?;
        if self.in_user_zone != self.in_tender_zone {
            write!(f, " ({} your time)", self.in_user_zone)?;
        }
        f.write_str(".")
    }
}
