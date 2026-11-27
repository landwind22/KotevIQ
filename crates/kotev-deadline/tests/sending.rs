#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Table, authority_in, confirmed};
use kotev_deadline::delivery::{
    AfterFailure, Attempt, DEFAULT_SMS_ROUTES, NextStep, Route, after_failure, standby_may_send,
};
use kotev_deadline::due::{DueRow, due};
use kotev_deadline::plan::{Audience, NotificationRow, Recipient, plan, replan};
use kotev_domain::DomainError;
use kotev_domain::ids::DeviceId;
use kotev_domain::notification::NotificationStatus;
use kotev_domain::tender::{Channel, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, ts, tz};

const LAGOS: &str = "Africa/Lagos";
const NOTHING: [DueRow; 0] = [];

/// The Lagos tender with SMS on, and its rows as planned on 10 January.
fn lagos_table() -> (World, Audience, Table) {
    let world = confirmed(World::deadline());
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.apply(&replan(&table.rows, &plan(&world.state(), &audience, true), world.now));
    (world, audience, table)
}

fn rows_at<'a>(table: &'a Table, at: &str) -> Vec<&'a NotificationRow> {
    table.rows.iter().filter(|r| r.slot.scheduled_at == ts(at)).collect()
}

fn sent_at(table: &Table, due_rows: &[DueRow]) -> Vec<(UtcMillis, Channel, bool)> {
    due_rows
        .iter()
        .map(|d| {
            let row = table.rows.iter().find(|r| r.notification_id == d.notification_id).unwrap();
            (row.slot.scheduled_at, row.slot.channel, d.late)
        })
        .collect()
}

// ---- due --------------------------------------------------------------------------------

#[test]
fn e_10_nothing_is_due_before_its_time() {
    let (world, audience, table) = lagos_table();
    let early = due(&table.rows, &world.state(), &audience, ts("2027-02-24T14:59:59.999Z"));
    assert!(early.send.is_empty() && early.expired.is_empty());
}

#[test]
fn e_10_a_row_is_due_at_its_time_and_late_only_after_two_minutes() {
    let (world, audience, table) = lagos_table();
    let state = world.state();
    let d14 = ts("2027-02-24T15:00:00Z");
    for (now, late) in
        [("2027-02-24T15:00:00Z", false), ("2027-02-24T15:02:00Z", false), ("2027-02-24T15:02:00.001Z", true)]
    {
        let out = due(&table.rows, &state, &audience, ts(now));
        assert_eq!(sent_at(&table, &out.send), [(d14, Channel::Email, late), (d14, Channel::Push, late)], "{now}");
    }
}

#[test]
fn e_10_after_sleep_every_missed_row_is_sent_late_in_order() {
    // The PC slept from before D-14 until an hour after D-3.
    let (world, audience, table) = lagos_table();
    let out = due(&table.rows, &world.state(), &audience, ts("2027-03-07T16:00:00Z"));
    let (d14, d7, d3) = (ts("2027-02-24T15:00:00Z"), ts("2027-03-03T15:00:00Z"), ts("2027-03-07T15:00:00Z"));
    assert_eq!(
        sent_at(&table, &out.send),
        [
            (d14, Channel::Email, true),
            (d14, Channel::Push, true),
            (d7, Channel::Email, true),
            (d7, Channel::Push, true),
            (d3, Channel::Email, true),
            (d3, Channel::Push, true),
            (d3, Channel::Sms, true),
        ]
    );
}

#[test]
fn e_10_a_missed_sms_waits_for_7_during_quiet_hours() {
    // The PC wakes at 23:30 WAT after D-3. Email and push go now; the SMS waits for 07:00 WAT.
    let (world, audience, table) = lagos_table();
    let state = world.state();
    let d3 = ts("2027-03-07T15:00:00Z");
    let mut rows = table.rows.clone();
    rows.retain(|r| r.slot.scheduled_at == d3);

    let night = due(&rows, &state, &audience, ts("2027-03-07T22:30:00Z"));
    assert_eq!(sent_at(&table, &night.send), [(d3, Channel::Email, true), (d3, Channel::Push, true)]);
    let morning = due(&rows, &state, &audience, ts("2027-03-08T06:00:00Z"));
    assert!(sent_at(&table, &morning.send).contains(&(d3, Channel::Sms, true)));
}

#[test]
fn uc_02_nothing_is_sent_before_the_authority_confirms_the_deadline() {
    let (_, audience, table) = lagos_table();
    let mut unconfirmed = World::new();
    unconfirmed.create_tender();
    let out = due(&table.rows, &unconfirmed.state(), &audience, ts("2027-03-08T12:00:00Z"));
    assert!(out.send.is_empty() && out.expired.is_empty());
}

#[test]
fn nothing_is_sent_once_the_tender_is_submitted() {
    let (world, audience, table) = lagos_table();
    let mut state = world.state();
    state.tender.as_mut().unwrap().status = TenderStatus::Submitted;
    assert_eq!(due(&table.rows, &state, &audience, ts("2027-03-08T12:00:00Z")).send, NOTHING);
}

#[test]
fn e_10_rows_still_scheduled_at_the_deadline_expire_instead_of_sending() {
    let (world, audience, table) = lagos_table();
    let out = due(&table.rows, &world.state(), &audience, ts("2027-03-10T15:00:00Z"));
    assert_eq!(out.send, NOTHING);
    assert_eq!(out.expired.len(), table.rows.len());
}

#[test]
fn e_10_only_scheduled_rows_are_due() {
    let (world, audience, mut table) = lagos_table();
    let d14: Vec<_> = rows_at(&table, "2027-02-24T15:00:00Z").iter().map(|r| r.notification_id).collect();
    table.set_status(d14[0], NotificationStatus::Sent);
    table.set_status(d14[1], NotificationStatus::Failed);
    let out = due(&table.rows, &world.state(), &audience, ts("2027-02-24T15:00:00Z"));
    assert!(out.send.is_empty(), "{out:?}");
}

#[test]
fn due_sends_only_to_recipients_still_in_the_audience() {
    let world = confirmed(World::deadline());
    let with_bid_manager = Audience {
        authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
        bid_manager: Some(Recipient { key_id: world.bid_manager, tz: tz(LAGOS) }),
    };
    let mut table = Table::default();
    table.apply(&replan(&table.rows, &plan(&world.state(), &with_bid_manager, false), world.now));
    let now = ts("2027-02-24T15:00:00Z");
    assert_eq!(due(&table.rows, &world.state(), &with_bid_manager, now).send.len(), 4);

    let opted_out = authority_in(&world, LAGOS);
    let out = due(&table.rows, &world.state(), &opted_out, now);
    let recipients: Vec<_> = out
        .send
        .iter()
        .map(|d| table.rows.iter().find(|r| r.notification_id == d.notification_id).unwrap().slot.recipient)
        .collect();
    assert_eq!(recipients, [world.authority, world.authority]);
}

#[test]
fn due_ignores_rows_of_another_tender() {
    let (world, audience, mut table) = lagos_table();
    for row in &mut table.rows {
        row.slot.tender_id = id(999);
    }
    assert_eq!(due(&table.rows, &world.state(), &audience, ts("2027-03-08T12:00:00Z")).send, NOTHING);
}

// ---- retries and failover ---------------------------------------------------------------

fn authority_pc() -> DeviceId {
    id(101)
}

fn standby_pc() -> DeviceId {
    id(102)
}

fn attempts(steps: &[(Route, &str)]) -> Vec<Attempt> {
    steps.iter().map(|(route, at)| Attempt { device_id: authority_pc(), route: *route, at: ts(at) }).collect()
}

fn retry(route: Route, at: &str) -> AfterFailure {
    AfterFailure { status: NotificationStatus::Failed, next: NextStep::Retry { route, at: ts(at) } }
}

fn escalated(email_the_authority: bool) -> AfterFailure {
    AfterFailure { status: NotificationStatus::Escalated, next: NextStep::Escalate { email_the_authority } }
}

#[test]
fn email_is_tried_three_times_over_thirty_minutes_then_escalated() {
    let sending = NotificationStatus::Sending;
    let routes = [Route::Email];
    let mut log = vec![(Route::Email, "2027-03-07T15:00:00Z")];
    assert_eq!(
        after_failure(sending, Channel::Email, &routes, &attempts(&log)),
        Ok(retry(Route::Email, "2027-03-07T15:15:00Z"))
    );
    log.push((Route::Email, "2027-03-07T15:15:00Z"));
    assert_eq!(
        after_failure(sending, Channel::Email, &routes, &attempts(&log)),
        Ok(retry(Route::Email, "2027-03-07T15:30:00Z"))
    );
    log.push((Route::Email, "2027-03-07T15:30:00Z"));
    assert_eq!(after_failure(sending, Channel::Email, &routes, &attempts(&log)), Ok(escalated(false)));
}

#[test]
fn sms_fails_over_from_a_to_b_to_c_then_escalates_with_an_email() {
    use Route::{SmsAggregator, SmsAndroid, SmsModem};
    let sending = NotificationStatus::Sending;
    let mut log = vec![];
    let steps = [
        ((SmsAndroid, "2027-03-07T15:00:00Z"), retry(SmsAndroid, "2027-03-07T15:05:00Z")),
        ((SmsAndroid, "2027-03-07T15:05:00Z"), retry(SmsModem, "2027-03-07T15:05:00Z")),
        ((SmsModem, "2027-03-07T15:05:01Z"), retry(SmsModem, "2027-03-07T15:10:01Z")),
        ((SmsModem, "2027-03-07T15:10:01Z"), retry(SmsAggregator, "2027-03-07T15:10:01Z")),
        ((SmsAggregator, "2027-03-07T15:10:02Z"), retry(SmsAggregator, "2027-03-07T15:15:02Z")),
        ((SmsAggregator, "2027-03-07T15:15:02Z"), escalated(true)),
    ];
    for (attempt, expected) in steps {
        log.push(attempt);
        assert_eq!(
            after_failure(sending, Channel::Sms, &DEFAULT_SMS_ROUTES, &attempts(&log)),
            Ok(expected),
            "after {log:?}"
        );
    }
}

#[test]
fn sms_failover_follows_the_order_the_authority_set() {
    let order = [Route::SmsModem, Route::SmsAndroid];
    let log = attempts(&[(Route::SmsModem, "2027-03-07T15:00:00Z"), (Route::SmsModem, "2027-03-07T15:05:00Z")]);
    assert_eq!(
        after_failure(NotificationStatus::Sending, Channel::Sms, &order, &log),
        Ok(retry(Route::SmsAndroid, "2027-03-07T15:05:00Z"))
    );
}

#[test]
fn a_failed_push_is_escalated_with_an_email() {
    let log = attempts(&[(Route::Push, "2027-03-07T15:00:00Z")]);
    assert_eq!(after_failure(NotificationStatus::Sending, Channel::Push, &[Route::Push], &log), Ok(escalated(true)));
}

#[test]
fn a_failure_is_recorded_only_on_a_row_that_was_sending() {
    let log = attempts(&[(Route::Email, "2027-03-07T15:00:00Z")]);
    for status in [NotificationStatus::Scheduled, NotificationStatus::Sent, NotificationStatus::Cancelled] {
        assert_eq!(
            after_failure(status, Channel::Email, &[Route::Email], &log),
            Err(DomainError::WrongNotificationState)
        );
    }
    assert_eq!(
        after_failure(NotificationStatus::Sending, Channel::Email, &[Route::Email], &[]),
        Err(DomainError::WrongNotificationState)
    );
}

// ---- standby sender ---------------------------------------------------------------------

#[test]
fn standby_sends_only_15_minutes_after_with_no_attempt_from_the_authority_pc() {
    let (_, _, table) = lagos_table();
    let email = **rows_at(&table, "2027-03-07T15:00:00Z").iter().find(|r| r.slot.channel == Channel::Email).unwrap();
    let authority = authority_pc();

    assert!(!standby_may_send(&email, &[], authority, ts("2027-03-07T15:14:59.999Z")));
    assert!(standby_may_send(&email, &[], authority, ts("2027-03-07T15:15:00Z")));

    let from_authority = attempts(&[(Route::Email, "2027-03-07T15:16:00Z")]);
    assert!(!standby_may_send(&email, &from_authority, authority, ts("2027-03-07T15:20:00Z")));

    let own = [Attempt { device_id: standby_pc(), route: Route::Email, at: ts("2027-03-07T15:15:00Z") }];
    assert!(standby_may_send(&email, &own, authority, ts("2027-03-07T15:20:00Z")));
}

#[test]
fn standby_never_sends_an_in_app_reminder_or_a_row_already_handled() {
    let (_, _, table) = lagos_table();
    let email = **rows_at(&table, "2027-03-07T15:00:00Z").iter().find(|r| r.slot.channel == Channel::Email).unwrap();
    let late = ts("2027-03-07T16:00:00Z");

    let mut in_app = email;
    in_app.slot.channel = Channel::InApp;
    assert!(!standby_may_send(&in_app, &[], authority_pc(), late));

    let mut sent = email;
    sent.status = NotificationStatus::Sent;
    assert!(!standby_may_send(&sent, &[], authority_pc(), late));
}
