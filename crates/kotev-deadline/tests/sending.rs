#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;

use common::{Table, authority_in, confirmed};
use kotev_deadline::delivery::{
    AfterFailure, Attempt, DEFAULT_SMS_ROUTES, NextStep, Route, after_failure, next_route, standby_may_send,
};
use kotev_deadline::plan::{Audience, NotificationRow, Recipient};
use kotev_deadline::schedule::{DueRow, tick};
use kotev_domain::DomainError;
use kotev_domain::ids::DeviceId;
use kotev_domain::notification::NotificationStatus;
use kotev_domain::tender::{Channel, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, ts, tz, workpack};

const LAGOS: &str = "Africa/Lagos";
const NOTHING: [DueRow; 0] = [];

/// The Lagos tender with SMS on, and its rows as planned on 10 January.
fn lagos_table() -> (World, Audience, Table) {
    let world = confirmed(World::deadline());
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, world.now);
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
    let early = tick(&table.rows, &world.state(), &audience, true, ts("2027-02-24T14:59:59.999Z"));
    assert!(early.is_empty(), "{early:?}");
}

#[test]
fn e_10_a_row_is_due_at_its_time_and_late_only_after_two_minutes() {
    let (world, audience, table) = lagos_table();
    let state = world.state();
    let d14 = ts("2027-02-24T15:00:00Z");
    for (now, late) in
        [("2027-02-24T15:00:00Z", false), ("2027-02-24T15:02:00Z", false), ("2027-02-24T15:02:00.001Z", true)]
    {
        let out = tick(&table.rows, &state, &audience, true, ts(now));
        assert_eq!(sent_at(&table, &out.send), [(d14, Channel::Email, late), (d14, Channel::Push, late)], "{now}");
    }
}

#[test]
fn e_10_after_sleep_only_the_newest_missed_reminder_per_channel_is_sent_and_the_older_ones_expire() {
    // The PC slept from before D-14 until an hour after D-3. One late reminder per channel, not
    // three: D-14 and D-7 would only repeat D-3 with older figures.
    let (world, audience, mut table) = lagos_table();
    let state = world.state();
    let now = ts("2027-03-07T16:00:00Z");
    let out = tick(&table.rows, &state, &audience, true, now);
    let d3 = ts("2027-03-07T15:00:00Z");
    assert_eq!(
        sent_at(&table, &out.send),
        [(d3, Channel::Email, true), (d3, Channel::Push, true), (d3, Channel::Sms, true)]
    );
    let older: BTreeSet<_> =
        table.rows.iter().filter(|r| r.slot.scheduled_at < d3).map(|r| r.notification_id).collect();
    assert_eq!(older.len(), 4);
    assert_eq!(out.cancel.iter().copied().collect::<BTreeSet<_>>(), older);

    // The caller sent D-3 but never cancelled the older rows: they still do not go out.
    for d in &out.send {
        table.set_status(d.notification_id, NotificationStatus::Sent);
    }
    let next_tick = tick(&table.rows, &state, &audience, true, ts("2027-03-07T16:01:00Z"));
    assert_eq!(next_tick.send, NOTHING);
    assert_eq!(next_tick.cancel.iter().copied().collect::<BTreeSet<_>>(), older);
}

#[test]
fn e_10_a_pc_that_slept_for_weeks_wakes_to_one_late_reminder_per_recipient_and_channel() {
    // Ported from the review probe: Authority and Bid Manager, SMS on, PC off from before D-14
    // until 09:00 WAT on D-2. It used to send fourteen messages at once.
    let world = confirmed(World::deadline());
    let audience = Audience {
        authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
        bid_managers: vec![Recipient { key_id: world.bid_manager, tz: tz(LAGOS) }],
    };
    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, world.now);
    let out = tick(&table.rows, &world.state(), &audience, true, ts("2027-03-08T08:00:00Z"));
    let d3 = ts("2027-03-07T15:00:00Z");
    let sent = sent_at(&table, &out.send);
    assert_eq!(sent.len(), 6, "{sent:?}");
    assert!(sent.iter().all(|(at, _, late)| *at == d3 && *late), "{sent:?}");
    assert_eq!(out.cancel.len(), 8);
}

#[test]
fn e_10_a_missed_sms_waits_for_7_during_quiet_hours() {
    // The PC wakes at 23:30 WAT after D-3. Email and push go now; the SMS waits for 07:00 WAT.
    let (world, audience, table) = lagos_table();
    let state = world.state();
    let d3 = ts("2027-03-07T15:00:00Z");
    let mut rows = table.rows.clone();
    rows.retain(|r| r.slot.scheduled_at == d3);

    let night = tick(&rows, &state, &audience, true, ts("2027-03-07T22:30:00Z"));
    assert_eq!(sent_at(&table, &night.send), [(d3, Channel::Email, true), (d3, Channel::Push, true)]);
    let morning = tick(&rows, &state, &audience, true, ts("2027-03-08T06:00:00Z"));
    assert!(sent_at(&table, &morning.send).contains(&(d3, Channel::Sms, true)));
}

#[test]
fn uc_02_nothing_is_sent_before_the_authority_confirms_the_deadline() {
    let (_, audience, table) = lagos_table();
    let mut unconfirmed = World::new();
    unconfirmed.create_tender();
    let out = tick(&table.rows, &unconfirmed.state(), &audience, true, ts("2027-03-08T12:00:00Z"));
    assert!(out.send.is_empty() && out.create.is_empty(), "{out:?}");
}

#[test]
fn nothing_is_sent_once_the_tender_is_submitted() {
    let (world, audience, table) = lagos_table();
    let mut state = world.state();
    state.tender.as_mut().unwrap().status = TenderStatus::Submitted;
    let out = tick(&table.rows, &state, &audience, true, ts("2027-03-08T12:00:00Z"));
    assert_eq!(out.send, NOTHING);
    assert_eq!(out.cancel.len(), table.rows.len(), "every row still to go out is withdrawn");
}

#[test]
fn e_10_rows_still_scheduled_at_the_deadline_expire_instead_of_sending() {
    let (world, audience, table) = lagos_table();
    let out = tick(&table.rows, &world.state(), &audience, true, ts("2027-03-10T15:00:00Z"));
    assert_eq!(out.send, NOTHING);
    assert_eq!(out.cancel.len(), table.rows.len());
    assert!(out.create.is_empty() && out.escalate.is_empty(), "{out:?}");
}

#[test]
fn e_10_a_sent_row_is_not_due_and_a_failed_row_waits_for_its_retry_time() {
    // This test used to say a failed row is never due, which stranded every failed reminder.
    let (world, audience, mut table) = lagos_table();
    let state = world.state();
    let d14: Vec<_> = rows_at(&table, "2027-02-24T15:00:00Z").iter().map(|r| r.notification_id).collect();
    table.set_status(d14[0], NotificationStatus::Sent);
    table.set_status(d14[1], NotificationStatus::Failed { retry_at: ts("2027-02-24T15:15:00Z") });
    assert_eq!(tick(&table.rows, &state, &audience, true, ts("2027-02-24T15:14:59.999Z")).send, NOTHING);
    let retry = tick(&table.rows, &state, &audience, true, ts("2027-02-24T15:15:00Z"));
    assert_eq!(retry.send, [DueRow { notification_id: d14[1], late: false }]);
}

#[test]
fn e_10_a_claim_a_live_sender_holds_is_not_due_until_its_lease_lapses() {
    // Crash after the claim, or after a send that left but was never recorded: the row looks the
    // same. Within the lease a second process (the app and the headless run) keeps off it; after
    // the lease it is retried at once, as a failed attempt would be. A duplicate is better than a
    // missed deadline.
    let (world, audience, mut table) = lagos_table();
    let state = world.state();
    let d7 = ts("2027-03-03T15:00:00Z");
    let email = rows_at(&table, "2027-03-03T15:00:00Z")
        .iter()
        .find(|r| r.slot.channel == Channel::Email)
        .unwrap()
        .notification_id;
    table.set_status(email, NotificationStatus::Sending { claimed_at: d7 });

    let held = tick(&table.rows, &state, &audience, true, ts("2027-03-03T15:04:59.999Z"));
    assert!(held.send.iter().all(|d| d.notification_id != email), "{held:?}");
    let lapsed = tick(&table.rows, &state, &audience, true, ts("2027-03-03T15:05:00Z"));
    assert!(lapsed.send.contains(&DueRow { notification_id: email, late: false }), "{lapsed:?}");
}

#[test]
fn e_10_a_failure_recorded_before_a_crash_is_retried_on_the_route_its_log_gives() {
    // The SMS went out on route A at D-3 and failed; the app recorded it and was killed. A new
    // process knows only the stored row and its log.
    let (world, audience, mut table) = lagos_table();
    let d3 = ts("2027-03-07T15:00:00Z");
    let sms = **rows_at(&table, "2027-03-07T15:00:00Z").iter().find(|r| r.slot.channel == Channel::Sms).unwrap();
    let log = attempts(&[(Route::SmsAndroid, "2027-03-07T15:00:00Z")]);
    let failed =
        after_failure(NotificationStatus::Sending { claimed_at: d3 }, Channel::Sms, &DEFAULT_SMS_ROUTES, &log).unwrap();
    table.set_status(sms.notification_id, failed.status);

    let state = world.state();
    assert!(
        tick(&table.rows, &state, &audience, true, ts("2027-03-07T15:04:00Z"))
            .send
            .iter()
            .all(|d| d.notification_id != sms.notification_id)
    );
    let retry = tick(&table.rows, &state, &audience, true, ts("2027-03-07T15:05:00Z"));
    assert!(retry.send.contains(&DueRow { notification_id: sms.notification_id, late: false }), "{retry:?}");
    assert_eq!(failed.next, NextStep::Retry { route: Route::SmsAndroid, at: ts("2027-03-07T15:05:00Z") });
    assert_eq!(next_route(Channel::Sms, &DEFAULT_SMS_ROUTES, &log), Some(Route::SmsAndroid));
}

#[test]
fn quiet_hours_let_an_on_time_sms_retry_through_but_hold_one_the_pc_slept_through() {
    // The D-3 SMS failed and its retry falls at 21:00 WAT. On time it is part of the same send;
    // three minutes late it is a missed SMS like any other and waits for 07:00.
    let (world, audience, mut table) = lagos_table();
    let sms = rows_at(&table, "2027-03-07T15:00:00Z")
        .iter()
        .find(|r| r.slot.channel == Channel::Sms)
        .unwrap()
        .notification_id;
    let retry_at = ts("2027-03-07T20:00:00Z");
    table.set_status(sms, NotificationStatus::Failed { retry_at });
    let state = world.state();
    let on_time = tick(&table.rows, &state, &audience, true, retry_at);
    assert!(on_time.send.contains(&DueRow { notification_id: sms, late: false }), "{on_time:?}");
    let late = tick(&table.rows, &state, &audience, true, ts("2027-03-07T20:03:00Z"));
    assert!(late.send.iter().all(|d| d.notification_id != sms), "{late:?}");
    let morning = tick(&table.rows, &state, &audience, true, ts("2027-03-08T06:00:00Z"));
    assert!(morning.send.contains(&DueRow { notification_id: sms, late: true }), "{morning:?}");
}

#[test]
fn e_10_reminders_a_crash_left_sending_or_failed_come_back_as_due() {
    // Ported from the review probe. At D-1 the app claimed the six D-1 rows, tried three of them,
    // recorded the failures and was killed. Three hours later every one of them is due again.
    let world = confirmed(World::deadline());
    let audience = Audience {
        authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
        bid_managers: vec![Recipient { key_id: world.bid_manager, tz: tz(LAGOS) }],
    };
    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, world.now);
    let d1 = ts("2027-03-09T15:00:00Z");
    let mut stuck = BTreeSet::new();
    for row in table.rows.iter_mut().filter(|r| r.slot.scheduled_at <= d1) {
        row.status = if row.slot.scheduled_at < d1 {
            NotificationStatus::Sent
        } else if stuck.len() % 2 == 0 {
            NotificationStatus::Sending { claimed_at: d1 }
        } else {
            NotificationStatus::Failed { retry_at: ts("2027-03-09T15:15:00Z") }
        };
        if row.slot.scheduled_at == d1 {
            stuck.insert(row.notification_id);
        }
    }
    assert_eq!(stuck.len(), 6);

    let out = tick(&table.rows, &world.state(), &audience, true, ts("2027-03-09T18:00:00Z"));
    assert_eq!(out.send.iter().map(|d| d.notification_id).collect::<BTreeSet<_>>(), stuck);
    assert!(out.send.iter().all(|d| d.late));
}

#[test]
fn due_sends_only_to_recipients_still_in_the_audience() {
    let world = confirmed(World::deadline());
    let with_bid_manager = Audience {
        authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
        bid_managers: vec![Recipient { key_id: world.bid_manager, tz: tz(LAGOS) }],
    };
    let mut table = Table::default();
    table.tick(&world.state(), &with_bid_manager, false, world.now);
    let now = ts("2027-02-24T15:00:00Z");
    assert_eq!(tick(&table.rows, &world.state(), &with_bid_manager, false, now).send.len(), 4);

    let opted_out = authority_in(&world, LAGOS);
    let out = tick(&table.rows, &world.state(), &opted_out, false, now);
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
        row.slot.tender_id = workpack(999);
    }
    assert_eq!(tick(&table.rows, &world.state(), &audience, true, ts("2027-03-08T12:00:00Z")).send, NOTHING);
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
    AfterFailure {
        status: NotificationStatus::Failed { retry_at: ts(at) },
        next: NextStep::Retry { route, at: ts(at) },
    }
}

/// A row claimed at D-3.
fn sending() -> NotificationStatus {
    NotificationStatus::Sending { claimed_at: ts("2027-03-07T15:00:00Z") }
}

fn escalated(email_the_authority: bool) -> AfterFailure {
    AfterFailure { status: NotificationStatus::Escalated, next: NextStep::Escalate { email_the_authority } }
}

#[test]
fn email_is_tried_three_times_over_thirty_minutes_then_escalated() {
    let sending = sending();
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
    let sending = sending();
    let mut log = vec![];
    let steps = [
        ((SmsAndroid, "2027-03-07T15:00:00Z"), retry(SmsAndroid, "2027-03-07T15:05:00Z")),
        ((SmsAndroid, "2027-03-07T15:05:00Z"), retry(SmsModem, "2027-03-07T15:05:00Z")),
        ((SmsModem, "2027-03-07T15:05:01Z"), retry(SmsModem, "2027-03-07T15:10:01Z")),
        ((SmsModem, "2027-03-07T15:10:01Z"), retry(SmsAggregator, "2027-03-07T15:10:01Z")),
        ((SmsAggregator, "2027-03-07T15:10:02Z"), retry(SmsAggregator, "2027-03-07T15:15:02Z")),
        ((SmsAggregator, "2027-03-07T15:15:02Z"), escalated(true)),
    ];
    assert_eq!(next_route(Channel::Sms, &DEFAULT_SMS_ROUTES, &[]), Some(SmsAndroid), "a row never tried takes route A");
    for (attempt, expected) in steps {
        log.push(attempt);
        assert_eq!(
            after_failure(sending, Channel::Sms, &DEFAULT_SMS_ROUTES, &attempts(&log)),
            Ok(expected),
            "after {log:?}"
        );
        // A process started after a crash reads the same route from the log alone.
        let from_log = next_route(Channel::Sms, &DEFAULT_SMS_ROUTES, &attempts(&log));
        let decided = match expected.next {
            NextStep::Retry { route, .. } => Some(route),
            NextStep::Escalate { .. } => None,
        };
        assert_eq!(from_log, decided, "after {log:?}");
    }
}

#[test]
fn sms_failover_follows_the_order_the_authority_set() {
    let order = [Route::SmsModem, Route::SmsAndroid];
    let log = attempts(&[(Route::SmsModem, "2027-03-07T15:00:00Z"), (Route::SmsModem, "2027-03-07T15:05:00Z")]);
    assert_eq!(
        after_failure(sending(), Channel::Sms, &order, &log),
        Ok(retry(Route::SmsAndroid, "2027-03-07T15:05:00Z"))
    );
}

#[test]
fn a_failed_push_is_escalated_with_an_email() {
    let log = attempts(&[(Route::Push, "2027-03-07T15:00:00Z")]);
    assert_eq!(after_failure(sending(), Channel::Push, &[Route::Push], &log), Ok(escalated(true)));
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
        after_failure(sending(), Channel::Email, &[Route::Email], &[]),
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

#[test]
fn standby_sends_again_after_its_own_crash_or_failed_try_but_not_over_its_own_live_claim() {
    let (_, _, table) = lagos_table();
    let email = **rows_at(&table, "2027-03-07T15:00:00Z").iter().find(|r| r.slot.channel == Channel::Email).unwrap();
    let own = [Attempt { device_id: standby_pc(), route: Route::Email, at: ts("2027-03-07T15:15:00Z") }];

    let claimed =
        NotificationRow { status: NotificationStatus::Sending { claimed_at: ts("2027-03-07T15:15:00Z") }, ..email };
    assert!(!standby_may_send(&claimed, &[], authority_pc(), ts("2027-03-07T15:19:59.999Z")));
    assert!(standby_may_send(&claimed, &[], authority_pc(), ts("2027-03-07T15:20:00Z")), "its own claim lapsed");

    let failed =
        NotificationRow { status: NotificationStatus::Failed { retry_at: ts("2027-03-07T15:30:00Z") }, ..email };
    assert!(standby_may_send(&failed, &own, authority_pc(), ts("2027-03-07T15:30:00Z")));
}
