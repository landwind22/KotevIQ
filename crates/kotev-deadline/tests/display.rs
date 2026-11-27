#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use kotev_deadline::clock::{ClockWrong, check_clock};
use kotev_deadline::countdown::countdown;
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_testkit::World;
use kotev_testkit::fixtures::{ts, tz};

#[test]
fn fr_89_the_countdown_shows_days_and_hours_in_the_tender_and_user_zones() {
    let line = countdown(&World::deadline(), &tz("Europe/London"), ts("2027-03-07T09:30:00Z"));
    assert_eq!((line.days, line.hours, line.closed), (3, 5, false));
    assert_eq!(
        line.to_string(),
        "3 days 5 hours left. Closes Wed 10 Mar 2027, 16:00 WAT (Wed 10 Mar 2027, 15:00 GMT your time)."
    );
}

#[test]
fn fr_89_the_user_time_is_left_out_when_it_reads_the_same() {
    let line = countdown(&World::deadline(), &tz("Africa/Lagos"), ts("2027-03-09T14:00:00Z"));
    assert_eq!(line.to_string(), "1 day 1 hour left. Closes Wed 10 Mar 2027, 16:00 WAT.");
}

#[test]
fn fr_89_the_last_hours_and_the_close() {
    let lagos = tz("Africa/Lagos");
    let deadline = World::deadline();
    assert_eq!(
        countdown(&deadline, &lagos, ts("2027-03-10T10:00:00Z")).to_string(),
        "5 hours left. Closes Wed 10 Mar 2027, 16:00 WAT."
    );
    assert_eq!(
        countdown(&deadline, &lagos, ts("2027-03-10T14:30:00Z")).to_string(),
        "Less than 1 hour left. Closes Wed 10 Mar 2027, 16:00 WAT."
    );
    let closed = countdown(&deadline, &lagos, ts("2027-03-10T15:00:00Z"));
    assert_eq!((closed.days, closed.hours, closed.closed), (0, 0, true));
    assert_eq!(closed.to_string(), "Closed Wed 10 Mar 2027, 16:00 WAT.");
}

#[test]
fn fr_89_the_countdown_counts_elapsed_time_across_a_fall_back() {
    // 11:00 UTC on 30 October to noon GMT on 31 October is 25 hours: the clocks went back.
    let deadline = Deadline { at: ts("2027-10-31T12:00:00Z"), tz: tz("Europe/London") };
    let line = countdown(&deadline, &tz("Europe/London"), ts("2027-10-30T11:00:00Z"));
    assert_eq!((line.days, line.hours), (1, 1));
    assert_eq!(line.in_tender_zone, "Sun 31 Oct 2027, 12:00 GMT");
}

#[test]
fn n_19_a_clock_more_than_two_minutes_off_is_flagged() {
    let reference = ts("2027-03-07T12:00:00Z");
    let off_by = |ms: i64| UtcMillis::new(reference.get() + ms).unwrap();
    assert_eq!(check_clock(off_by(120_000), reference), None);
    assert_eq!(check_clock(off_by(-120_000), reference), None);
    assert_eq!(check_clock(off_by(120_001), reference), Some(ClockWrong { offset_ms: 120_001 }));
    assert_eq!(check_clock(off_by(-120_001), reference), Some(ClockWrong { offset_ms: -120_001 }));
}
