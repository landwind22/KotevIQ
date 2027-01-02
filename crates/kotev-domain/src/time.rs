//! Time. Timestamps are UTC epoch milliseconds (rule C-20). A deadline also keeps the
//! tender's IANA zone name, so a daylight-saving change cannot move it.

use std::fmt;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::error::DomainError;

/// A calendar date written inside a document. Not a timestamp.
pub type PlainDate = jiff::civil::Date;

const MILLIS_PER_DAY: i64 = 86_400_000;

/// An instant, stored as milliseconds since the Unix epoch in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "i64", into = "i64")]
pub struct UtcMillis(i64);

impl UtcMillis {
    pub fn new(millis: i64) -> Result<Self, DomainError> {
        Timestamp::from_millisecond(millis).map(|_| Self(millis)).map_err(|_| DomainError::TimestampOutOfRange)
    }

    pub const fn get(self) -> i64 {
        self.0
    }

    /// Adds whole days. Saturates at the largest representable instant.
    #[must_use]
    pub fn plus_days(self, days: u32) -> Self {
        let millis = self.0.saturating_add(i64::from(days).saturating_mul(MILLIS_PER_DAY));
        Self::new(millis).unwrap_or(Self(Timestamp::MAX.as_millisecond()))
    }

    fn timestamp(self) -> Timestamp {
        // `new` already proved the value is in range.
        Timestamp::from_millisecond(self.0).unwrap_or(Timestamp::UNIX_EPOCH)
    }

    /// The calendar date of this instant in the given zone.
    pub fn date_in(self, tz: &TzName) -> PlainDate {
        self.timestamp().to_zoned_datetime(tz.zone()).date()
    }

    /// The calendar date of this instant in UTC.
    pub fn utc_date(self) -> PlainDate {
        self.timestamp().to_zoned_datetime(TimeZone::UTC).date()
    }
}

impl TryFrom<i64> for UtcMillis {
    type Error = DomainError;
    fn try_from(millis: i64) -> Result<Self, Self::Error> {
        Self::new(millis)
    }
}

impl From<UtcMillis> for i64 {
    fn from(at: UtcMillis) -> Self {
        at.0
    }
}

/// An IANA time-zone name that the zone database bundled with the app knows.
///
/// The operating system's zone files are never read. Whether a name parses, and which date
/// an instant falls on, are part of how an event is judged, and every PC must judge alike.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TzName(String);

impl TzName {
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        // A fixed offset such as "+01:00" would ignore daylight saving, so only names pass.
        let is_named = name.contains('/') || name == "UTC";
        if is_named && TimeZone::get(name).is_ok() {
            Ok(Self(name.to_owned()))
        } else {
            Err(DomainError::UnknownTimeZone)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn zone(&self) -> TimeZone {
        // `parse` already proved the name resolves.
        TimeZone::get(&self.0).unwrap_or(TimeZone::UTC)
    }
}

impl TryFrom<String> for TzName {
    type Error = DomainError;
    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::parse(&name)
    }
}

impl From<TzName> for String {
    fn from(tz: TzName) -> Self {
        tz.0
    }
}

impl fmt::Display for TzName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A submission deadline: the instant, and the zone the tender states it in.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Deadline {
    pub at: UtcMillis,
    pub tz: TzName,
}

impl Deadline {
    /// Whole calendar days from `now` to the deadline, counted in the tender's zone.
    /// Negative once the deadline's date has passed.
    pub fn days_remaining(&self, now: UtcMillis) -> i32 {
        let today = now.date_in(&self.tz);
        let due = self.at.date_in(&self.tz);
        today.until(due).map_or(0, |span| span.get_days())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(text: &str) -> UtcMillis {
        UtcMillis::new(text.parse::<Timestamp>().unwrap().as_millisecond()).unwrap()
    }

    #[test]
    fn c_20_rejects_a_timestamp_outside_the_supported_range() {
        assert_eq!(UtcMillis::new(i64::MAX), Err(DomainError::TimestampOutOfRange));
        assert!(serde_json::from_str::<UtcMillis>(&i64::MAX.to_string()).is_err());
    }

    #[test]
    fn a_time_zone_must_be_a_named_iana_zone() {
        assert!(TzName::parse("Africa/Lagos").is_ok());
        assert!(TzName::parse("UTC").is_ok());
        assert_eq!(TzName::parse("+01:00"), Err(DomainError::UnknownTimeZone));
        assert_eq!(TzName::parse("Mars/Olympus"), Err(DomainError::UnknownTimeZone));
        assert_eq!(TzName::parse(""), Err(DomainError::UnknownTimeZone));
    }

    #[test]
    fn g_zone_rules_come_from_the_database_bundled_with_the_app_not_from_the_operating_system() {
        let database = format!("{:?}", jiff::tz::db());
        assert_eq!(database, "TimeZoneDatabase(Bundled(available))", "two PCs could disagree about an event's date");
    }

    #[test]
    fn days_remaining_counts_calendar_days_in_the_tender_zone() {
        // 23:30 UTC on 9 March is already 10 March in Lagos (UTC+1).
        let deadline = Deadline { at: ms("2027-03-10T15:00:00Z"), tz: TzName::parse("Africa/Lagos").unwrap() };
        assert_eq!(deadline.days_remaining(ms("2027-03-09T23:30:00Z")), 0);
        assert_eq!(deadline.days_remaining(ms("2027-03-09T22:30:00Z")), 1);
        assert_eq!(deadline.days_remaining(ms("2027-02-24T12:00:00Z")), 14);
        assert_eq!(deadline.days_remaining(ms("2027-03-12T12:00:00Z")), -2);
    }

    #[test]
    fn days_remaining_survives_a_daylight_saving_change() {
        // London moves its clocks forward on 28 March 2027.
        let deadline = Deadline { at: ms("2027-03-30T11:00:00Z"), tz: TzName::parse("Europe/London").unwrap() };
        assert_eq!(deadline.days_remaining(ms("2027-03-27T12:00:00Z")), 3);
    }

    #[test]
    fn plus_days_saturates_instead_of_overflowing() {
        let late = UtcMillis::new(Timestamp::MAX.as_millisecond()).unwrap();
        assert_eq!(late.plus_days(u32::MAX), late);
        assert_eq!(ms("2027-01-01T00:00:00Z").plus_days(30), ms("2027-01-31T00:00:00Z"));
    }

    #[test]
    fn tz_name_and_utc_date_preserve_canonical_values() {
        let tz = TzName::parse("Africa/Lagos").unwrap();
        assert_eq!(tz.as_str(), "Africa/Lagos");
        assert_eq!(tz.to_string(), "Africa/Lagos");
        assert_eq!(String::from(tz), "Africa/Lagos");
        assert_eq!(ms("2027-03-09T23:30:00Z").utc_date(), "2027-03-09".parse::<PlainDate>().unwrap());
    }
}
