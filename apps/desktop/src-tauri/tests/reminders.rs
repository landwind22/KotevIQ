//! Reminder layer 3, `--deliver-due`, on a real store with routes that record what they are
//! given. Each run ticks every Work Pack, stores the tick's decisions, claims each due row and
//! records the attempt.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic in a test is a failed assertion")]
#![allow(clippy::print_stderr, reason = "a skipped test says why on stderr")]

mod common;

use std::collections::{BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::{Pc, Team, deadline, open_tender, sign_next, tender};
use kotev_app::ports::{NotificationRoute, ObjectName, PortError, PortErrorKind, PortResult};
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::RePin;
use kotev_deadline::delivery::Route;
#[cfg(unix)]
use kotev_desktop::reminders::SMS_HEALTH_CHECK_INTERVAL_MS;
use kotev_desktop::reminders::{
    Addresses, Delivery, NO_ROUTE, NotificationRoutesInput, RouteHealthStatus, Routes, WindowTick,
};
use kotev_desktop::secrets::{SecretName, SecretStore as _};
use kotev_desktop::views::PassView;
use kotev_desktop::{App, CommandError, ErrorCode};
use kotev_domain::event::{
    DeadlineChanged, DeadlineConfirmed, DocumentAdded, EventBody, MilestoneSet, SectionSeed, TenderCreated,
};
use kotev_domain::ids::{EventId, WorkpackId};
use kotev_domain::notification::{CLAIM_LEASE_MS, ExternalPayload, NotificationStatus};
use kotev_domain::org::{Department, KeyRing, Role};
use kotev_domain::tender::{Channel, DocKind, PageNo, ReadabilityReport};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_store::{LoggedAttempt, StagedKind};
use kotev_testkit::fixtures::{id, sha, text, ts, tz};

const EMAIL: &str = "authority@example.org";
const PUSH: &str = "authority-phone-token";
const CONFIRMED_AT: &str = "2027-02-01T10:00:00Z";
const D7: &str = "2027-03-03T15:00:00Z";
const MINUTE: i64 = 60_000;
/// N-01 for a deadline of 16:00 on 10 March in Lagos: D-14, D-7, D-3, D-1 and 07:00 on the day.
const SLOTS: [&str; 5] = [
    "2027-02-24T15:00:00Z",
    "2027-03-03T15:00:00Z",
    "2027-03-07T15:00:00Z",
    "2027-03-09T15:00:00Z",
    "2027-03-10T06:00:00Z",
];

#[derive(Debug, Clone, Copy)]
enum Answer {
    Fail(PortError),
    /// The message leaves and then the PC stops, before the send is recorded.
    Crash,
}

/// A route that records each message and answers from a script, then with a numbered reference.
struct FakeRoute {
    route: Route,
    channel: Channel,
    script: Mutex<VecDeque<Answer>>,
    sent: Mutex<Vec<(String, ExternalPayload)>>,
}

impl FakeRoute {
    fn new(route: Route, channel: Channel) -> Self {
        Self::scripted(route, channel, [])
    }

    fn scripted(route: Route, channel: Channel, script: impl IntoIterator<Item = Answer>) -> Self {
        Self { route, channel, script: Mutex::new(script.into_iter().collect()), sent: Mutex::default() }
    }

    fn sent(&self) -> Vec<(String, ExternalPayload)> {
        self.sent.lock().unwrap().clone()
    }
}

impl NotificationRoute for FakeRoute {
    fn channel(&self) -> Channel {
        self.channel
    }

    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String> {
        let answer = self.script.lock().unwrap().pop_front();
        let count = {
            let mut sent = self.sent.lock().unwrap();
            sent.push((recipient.to_owned(), payload.clone()));
            sent.len()
        };
        match answer {
            Some(Answer::Crash) => panic!("the PC stopped while the message was out"),
            Some(Answer::Fail(error)) => Err(error),
            None => Ok(format!("{:?}-ref-{count}", self.channel)),
        }
    }
}

fn plus(at: &str, ms: i64) -> UtcMillis {
    UtcMillis::new(ts(at).get() + ms).unwrap()
}

fn addresses(pc: &Pc) -> Addresses {
    Addresses::from([((pc.key_id, Channel::Email), EMAIL.to_owned()), ((pc.key_id, Channel::Push), PUSH.to_owned())])
}

/// One `--deliver-due` run on `pc` at `now`, through these routes, to the Authority's addresses.
fn deliver(pc: &Pc, routes: &[&FakeRoute], now: UtcMillis) -> Vec<Delivery> {
    let routes: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|route| (route.route, *route as &dyn NotificationRoute)).collect();
    pc.app().deliver_due(&routes, &addresses(pc), now).unwrap()
}

fn email_and_push() -> (FakeRoute, FakeRoute) {
    (FakeRoute::new(Route::Email, Channel::Email), FakeRoute::new(Route::Push, Channel::Push))
}

fn log(pc: &Pc, delivery: &Delivery) -> Vec<LoggedAttempt> {
    pc.app().reminder_log(delivery.notification_id).unwrap()
}

/// A second tender, in its own Work Pack, with its deadline confirmed by the Authority.
fn open_second_tender(team: &Team, deadline_at: &str) -> WorkpackId {
    let created = TenderCreated {
        title: text("Water Treatment Works"),
        sections: vec![
            SectionSeed { section_id: id(40), department: Department::Hse, owner_key_id: id(3) },
            SectionSeed { section_id: id(41), department: Department::Finance, owner_key_id: id(4) },
        ],
        ..tender(team.authority.app().device_id())
    };
    let workpack_id = team.bid_manager.app().open_work_pack(created).unwrap();
    team.sync_all();
    let confirmed = DeadlineConfirmed {
        deadline: Deadline { at: ts(deadline_at), tz: tz("Africa/Lagos") },
        submission_method: text("electronicSubmission"),
    };
    team.authority.app().execute(workpack_id, EventBody::DeadlineConfirmed(confirmed)).unwrap();
    team.sync_all();
    workpack_id
}

#[test]
fn layer_3_sends_each_due_external_reminder_through_its_route_with_only_the_c_12_fields() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let email = FakeRoute::new(Route::Email, Channel::Email);
    assert!(deliver(&team.authority, &[&email], ts(CONFIRMED_AT)).is_empty(), "nothing is due at confirmation");

    let sent = deliver(&team.authority, &[&email], plus(D7, MINUTE));

    let outcomes: Vec<_> = sent.iter().map(|d| (d.channel, d.late, d.outcome.clone())).collect();
    assert_eq!(outcomes, [(Channel::Email, false, Ok("Email-ref-1".into())), (Channel::Push, false, Err(NO_ROUTE))]);
    let payload =
        ExternalPayload { tender_title: "Gas Pipeline EPC, Lot 2".into(), deadline: deadline(), days_remaining: 7 };
    assert_eq!(email.sent(), [(EMAIL.to_owned(), payload.clone()), (EMAIL.to_owned(), payload)]);
    let status = |n: usize| {
        let rows = team.authority.app().reminders(workpack_id).unwrap();
        rows.iter().find(|r| r.notification_id == sent[n].notification_id).unwrap().status
    };
    assert_eq!(status(0), NotificationStatus::Sent);
    assert_eq!(
        status(1),
        NotificationStatus::Escalated,
        "a reminder no route can carry is shown on the Authority Desk"
    );
}

#[test]
fn layer_3_sends_nothing_once_the_deadline_has_passed() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (email, push) = email_and_push();
    deliver(&team.authority, &[&email, &push], ts(CONFIRMED_AT));
    assert!(deliver(&team.authority, &[&email, &push], deadline().at).is_empty(), "nothing goes out at the deadline");
    assert_eq!(email.sent().len(), 0);
    assert_eq!(push.sent().len(), 0);
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    assert_eq!(rows.len(), 10, "{rows:#?}");
    assert!(rows.iter().all(|r| r.status == NotificationStatus::Cancelled), "never tried, so withdrawn: {rows:#?}");
}

#[test]
fn e_10_every_owed_reminder_is_sent_once_and_recorded_from_confirmation_to_the_deadline() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (email, push) = email_and_push();
    let mut deliveries = deliver(&team.authority, &[&email, &push], ts(CONFIRMED_AT));
    for (n, slot) in SLOTS.iter().enumerate() {
        if n == 2 {
            team.authority.restart();
        }
        for offset in [-MINUTE, 0, MINUTE, 10 * MINUTE] {
            deliveries.extend(deliver(&team.authority, &[&email, &push], plus(slot, offset)));
        }
    }
    deliveries.extend(deliver(&team.authority, &[&email, &push], deadline().at));

    let mut expected: Vec<(Channel, UtcMillis)> =
        SLOTS.iter().flat_map(|slot| [(Channel::Email, ts(slot)), (Channel::Push, ts(slot))]).collect();
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    let mut got: Vec<(Channel, UtcMillis)> = deliveries
        .iter()
        .map(|d| (d.channel, rows.iter().find(|r| r.notification_id == d.notification_id).unwrap().slot.scheduled_at))
        .collect();
    expected.sort();
    got.sort();
    assert_eq!(got, expected, "each slot on each channel, once");
    assert_eq!(rows.len(), 10, "{rows:#?}");
    for row in &rows {
        assert_eq!(row.status, NotificationStatus::Sent, "{row:?}");
        let logged = team.authority.app().reminder_log(row.notification_id).unwrap();
        assert_eq!(logged.len(), 1, "{row:?}: {logged:?}");
        let route = if row.slot.channel == Channel::Email { "email" } else { "push" };
        assert_eq!(
            (logged[0].at, logged[0].route.as_deref(), logged[0].late),
            (row.slot.scheduled_at, Some(route), false)
        );
        assert!(logged[0].outcome.is_ok(), "{logged:?}");
    }
    let days: Vec<i32> =
        email.sent().iter().map(|(to, payload)| if to == EMAIL { payload.days_remaining } else { -1 }).collect();
    assert_eq!(days, [14, 7, 3, 1, 0]);
    assert_eq!(push.sent().len(), 5);
}

#[test]
fn e_10_a_failed_send_is_tried_again_at_its_retry_time_and_both_attempts_are_logged() {
    let team = Team::enrolled();
    open_tender(&team);
    let timeout = PortError::new(PortErrorKind::Unavailable, "smtp timeout");
    let email = FakeRoute::scripted(Route::Email, Channel::Email, [Answer::Fail(timeout)]);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    deliver(&team.authority, &[&email, &push], ts(CONFIRMED_AT));

    let first = deliver(&team.authority, &[&email, &push], ts(D7));
    let failed = first.iter().find(|d| d.channel == Channel::Email).unwrap();
    assert_eq!(failed.outcome, Err(timeout));
    for minutes in [1, 14] {
        assert!(deliver(&team.authority, &[&email, &push], plus(D7, minutes * MINUTE)).is_empty(), "{minutes} min");
    }
    let retried = deliver(&team.authority, &[&email, &push], plus(D7, 15 * MINUTE));
    let ids: Vec<_> = retried.iter().map(|d| (d.notification_id, d.outcome.clone())).collect();
    assert_eq!(ids, [(failed.notification_id, Ok("Email-ref-2".into()))], "email waits fifteen minutes to retry");
    let auth_dev = Some(team.authority.app().device_id());
    assert_eq!(
        log(&team.authority, failed),
        [
            LoggedAttempt {
                at: ts(D7),
                route: Some("email".into()),
                late: false,
                outcome: Err("unavailable: smtp timeout".into()),
                device_id: auth_dev,
            },
            LoggedAttempt {
                at: plus(D7, 15 * MINUTE),
                route: Some("email".into()),
                late: false,
                outcome: Ok("Email-ref-2".into()),
                device_id: auth_dev,
            },
        ]
    );
}

#[test]
fn adr_0029_a_failed_push_escalation_emails_the_authority() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let refused = PortError::new(PortErrorKind::Denied, "ntfy refused");
    let email = FakeRoute::new(Route::Email, Channel::Email);
    let push = FakeRoute::scripted(Route::Push, Channel::Push, [Answer::Fail(refused)]);
    deliver(&team.authority, &[&email, &push], ts(CONFIRMED_AT));

    let sent = deliver(&team.authority, &[&email, &push], ts(D7));
    let failed = sent.iter().find(|d| d.channel == Channel::Push).unwrap();
    assert_eq!(failed.outcome, Err(refused));
    let row = team
        .authority
        .app()
        .reminders(workpack_id)
        .unwrap()
        .into_iter()
        .find(|r| r.notification_id == failed.notification_id)
        .unwrap();
    assert_eq!(row.status, NotificationStatus::Escalated);
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7()], "the due email, then the Authority email");
}

#[test]
fn adr_0029_a_failed_email_escalation_does_not_email_the_authority_again() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let refused = PortError::new(PortErrorKind::Denied, "mailbox refused");
    let email = FakeRoute::scripted(
        Route::Email,
        Channel::Email,
        [Answer::Fail(refused), Answer::Fail(refused), Answer::Fail(refused)],
    );
    let push = FakeRoute::new(Route::Push, Channel::Push);
    deliver(&team.authority, &[&email, &push], ts(CONFIRMED_AT));

    deliver(&team.authority, &[&email, &push], ts(D7));
    deliver(&team.authority, &[&email, &push], plus(D7, 15 * MINUTE));
    let last = deliver(&team.authority, &[&email, &push], plus(D7, 30 * MINUTE));
    let failed = last.iter().find(|d| d.channel == Channel::Email).unwrap();
    assert_eq!(failed.outcome, Err(refused));
    let row = team
        .authority
        .app()
        .reminders(workpack_id)
        .unwrap()
        .into_iter()
        .find(|r| r.notification_id == failed.notification_id)
        .unwrap();
    assert_eq!(row.status, NotificationStatus::Escalated);
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7(), email_at_d7()], "three tries and no fourth email");
}

#[test]
fn adr_0029_a_push_reminder_with_no_route_emails_the_authority() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let email = FakeRoute::new(Route::Email, Channel::Email);
    deliver(&team.authority, &[&email], ts(CONFIRMED_AT));

    let sent = deliver(&team.authority, &[&email], ts(D7));
    let missing = sent.iter().find(|d| d.channel == Channel::Push).unwrap();
    assert_eq!(missing.outcome, Err(NO_ROUTE));
    let row = team
        .authority
        .app()
        .reminders(workpack_id)
        .unwrap()
        .into_iter()
        .find(|r| r.notification_id == missing.notification_id)
        .unwrap();
    assert_eq!(row.status, NotificationStatus::Escalated);
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7()], "the due email, then the Authority email");
}

#[test]
fn adr_0029_an_email_reminder_with_no_route_does_not_email_the_authority() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    deliver(&team.authority, &[&push], ts(CONFIRMED_AT));

    let sent = deliver(&team.authority, &[&push], ts(D7));
    let missing = sent.iter().find(|d| d.channel == Channel::Email).unwrap();
    assert_eq!(missing.outcome, Err(NO_ROUTE));
    let row = team
        .authority
        .app()
        .reminders(workpack_id)
        .unwrap()
        .into_iter()
        .find(|r| r.notification_id == missing.notification_id)
        .unwrap();
    assert_eq!(row.status, NotificationStatus::Escalated);
    assert_eq!(push.sent().len(), 1, "the due push, and no Authority email");
}

#[test]
fn n_03_a_due_in_app_milestone_reminder_raises_an_alert() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority
        .app()
        .execute(
            workpack_id,
            EventBody::MilestoneSet(MilestoneSet {
                milestone_id: id(70),
                name: text("Internal HSE review"),
                due_at: ts("2027-02-20T12:00:00Z"),
                channels: BTreeSet::from([Channel::InApp]),
            }),
        )
        .unwrap();
    deliver(&team.authority, &[], ts(CONFIRMED_AT));
    assert!(
        team.authority.app().my_in_app_alerts(workpack_id).unwrap().iter().all(|alert| alert.code != "N-03"),
        "the milestone is not due yet"
    );

    deliver(&team.authority, &[], ts("2027-02-20T12:00:00Z"));
    let alerts = team.authority.app().my_in_app_alerts(workpack_id).unwrap();
    assert!(alerts.iter().any(|alert| alert.code == "N-03"), "{alerts:?}");
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    let due = rows
        .iter()
        .find(|row| row.slot.channel == Channel::InApp && row.slot.scheduled_at == ts("2027-02-20T12:00:00Z"))
        .unwrap();
    assert_eq!(due.status, NotificationStatus::Sent, "{due:?}");
}

#[test]
fn n_03_a_due_os_milestone_reminder_is_claimed_and_shown_in_the_app() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority
        .app()
        .execute(
            workpack_id,
            EventBody::MilestoneSet(MilestoneSet {
                milestone_id: id(71),
                name: text("Internal commercial review"),
                due_at: ts("2027-02-20T12:00:00Z"),
                channels: BTreeSet::from([Channel::Os]),
            }),
        )
        .unwrap();
    deliver(&team.authority, &[], ts(CONFIRMED_AT));

    deliver(&team.authority, &[], ts("2027-02-20T12:00:00Z"));
    let alerts = team.authority.app().my_in_app_alerts(workpack_id).unwrap();
    assert!(alerts.iter().any(|alert| alert.code == "N-03"), "{alerts:?}");
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    let due = rows
        .iter()
        .find(|row| row.slot.channel == Channel::Os && row.slot.scheduled_at == ts("2027-02-20T12:00:00Z"))
        .unwrap();
    assert_eq!(due.status, NotificationStatus::Sent, "{due:?}");
}

#[test]
fn e_10_a_crash_between_the_claim_and_the_record_sends_the_reminder_again_after_the_claim_lease() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let email = FakeRoute::scripted(Route::Email, Channel::Email, [Answer::Crash]);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    deliver(&team.authority, &[&email, &push], ts(CONFIRMED_AT));

    let crashed = catch_unwind(AssertUnwindSafe(|| deliver(&team.authority, &[&email, &push], ts(D7))));
    assert!(crashed.is_err(), "the run stopped while the email was out");
    team.authority.restart();
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    let held = rows.iter().find(|r| r.status == NotificationStatus::Sending { claimed_at: ts(D7) }).unwrap();
    assert_eq!(held.slot.channel, Channel::Email);
    assert!(team.authority.app().reminder_log(held.notification_id).unwrap().is_empty(), "nothing was recorded");

    let within_lease = deliver(&team.authority, &[&email, &push], plus(D7, CLAIM_LEASE_MS - MINUTE));
    assert!(within_lease.iter().all(|d| d.notification_id != held.notification_id), "a live claim holds");
    let after_lease = deliver(&team.authority, &[&email, &push], plus(D7, CLAIM_LEASE_MS));
    let ids: Vec<_> = after_lease.iter().map(|d| (d.notification_id, d.outcome.is_ok())).collect();
    assert_eq!(ids, [(held.notification_id, true)]);
    assert_eq!(email.sent().len(), 2, "the message may have left before the crash, so it goes again");
    let logged = team.authority.app().reminder_log(held.notification_id).unwrap();
    assert_eq!(logged.iter().map(|a| a.at).collect::<Vec<_>>(), [plus(D7, CLAIM_LEASE_MS)]);
}

#[test]
fn c_12_the_reminder_log_holds_neither_the_message_nor_the_address() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let refused = PortError::new(PortErrorKind::Denied, "mailbox refused");
    let email = FakeRoute::scripted(Route::Email, Channel::Email, [Answer::Fail(refused)]);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    for at in [ts(CONFIRMED_AT), ts(D7), plus(D7, 15 * MINUTE)] {
        deliver(&team.authority, &[&email, &push], at);
    }

    let mut logged = Vec::new();
    for row in team.authority.app().reminders(workpack_id).unwrap() {
        logged.extend(team.authority.app().reminder_log(row.notification_id).unwrap());
    }
    assert_eq!(logged.len(), 3, "a failed and a sent email, and a sent push: {logged:?}");
    let routes_saw = format!("{:?}{:?}", email.sent(), push.sent());
    let log_holds = format!("{logged:?}");
    for secret in [EMAIL, PUSH, "Gas Pipeline EPC", "Africa/Lagos", "days_remaining"] {
        assert!(routes_saw.contains(secret), "the routes were given {secret}");
        assert!(!log_holds.contains(secret), "the log holds {secret}: {log_holds}");
    }
}

#[test]
fn e_10_a_deadline_confirmed_inside_its_last_reminder_window_is_reminded_in_the_same_run() {
    // Confirmed at 09:00 in Lagos for 21:00 the same day: every slot, the 07:00 one included,
    // has passed. The run creates the newest slot's rows and sends them at once, late.
    let team = Team::enrolled();
    let workpack_id = open_second_tender(&team, "2027-02-01T20:00:00Z");
    let (email, push) = email_and_push();
    let sent = deliver(&team.authority, &[&email, &push], ts("2027-02-01T12:00:00Z"));
    let outcomes: Vec<_> = sent.iter().map(|d| (d.channel, d.late, d.outcome.clone())).collect();
    assert_eq!(
        outcomes,
        [(Channel::Email, true, Ok("Email-ref-1".into())), (Channel::Push, true, Ok("Push-ref-1".into()))]
    );
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    let morning = ts("2027-02-01T06:00:00Z");
    assert!(rows.iter().all(|r| r.slot.scheduled_at == morning && r.status == NotificationStatus::Sent), "{rows:#?}");
}

#[test]
fn e_02_a_tick_for_one_tender_never_touches_another_tenders_reminders() {
    let team = Team::enrolled();
    let first = open_tender(&team);
    let second = open_second_tender(&team, "2027-03-20T15:00:00Z");
    let (email, push) = email_and_push();
    deliver(&team.authority, &[&email, &push], ts("2027-02-01T12:00:00Z"));
    let app = team.authority.app();
    let before = app.reminders(first).unwrap();
    assert_eq!((before.len(), app.reminders(second).unwrap().len()), (10, 10));

    let moved = Deadline { at: ts("2027-03-24T15:00:00Z"), tz: tz("Africa/Lagos") };
    let change = DeadlineChanged { change_id: id(42), deadline: moved, source_doc_id: None };
    app.execute(second, EventBody::DeadlineChanged(change)).unwrap();
    assert!(
        deliver(&team.authority, &[&email, &push], ts("2027-02-02T09:00:00Z")).is_empty(),
        "nothing is due the day after"
    );
    assert_eq!(app.reminders(first).unwrap(), before, "the first tender's rows are as they were");
    let statuses: Vec<_> = app.reminders(second).unwrap().iter().map(|r| r.status).collect();
    let cancelled = statuses.iter().filter(|s| **s == NotificationStatus::Cancelled).count();
    let scheduled = statuses.iter().filter(|s| **s == NotificationStatus::Scheduled).count();
    assert_eq!((cancelled, scheduled), (10, 10), "the moved tender replans its own rows");

    let sent = deliver(&team.authority, &[&email, &push], ts(D7));
    assert!(sent.iter().all(|d| before.iter().any(|r| r.notification_id == d.notification_id)), "{sent:?}");
    let titles: Vec<String> = email.sent().into_iter().map(|(_, payload)| payload.tender_title).collect();
    assert_eq!(titles, ["Gas Pipeline EPC, Lot 2"]);
    deliver(&team.authority, &[&email, &push], ts("2027-03-17T15:00:00Z"));
    let titles: Vec<String> = email.sent().into_iter().map(|(_, payload)| payload.tender_title).collect();
    assert_eq!(titles, ["Gas Pipeline EPC, Lot 2", "Water Treatment Works"]);
}

fn open_window(pc: &mut Pc, every: Duration, email: &Arc<FakeRoute>) -> (Arc<App>, WindowTick) {
    let app = pc.app.take().unwrap();
    let routes: Routes = vec![(Route::Email, email.clone())];
    let window = WindowTick::start(app.clone(), every, routes, addresses(pc)).unwrap();
    (app, window)
}

fn close_window(pc: &mut Pc, app: Arc<App>, window: WindowTick) {
    window.stop();
    assert!(Arc::try_unwrap(app).is_ok(), "the tick still holds the app");
    pc.restart();
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "the window never got to {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn email_at_d7() -> (String, ExternalPayload) {
    let payload =
        ExternalPayload { tender_title: "Gas Pipeline EPC, Lot 2".into(), deadline: deadline(), days_remaining: 7 };
    (EMAIL.to_owned(), payload)
}

/// ADR-0047: the open window turns the headless run away, so it sends what is due itself.
#[test]
fn adr_0047_the_window_sends_a_reminder_due_when_it_opens_and_stops_at_once_when_it_closes() {
    let mut team = Team::enrolled();
    open_tender(&team);
    let email = Arc::new(FakeRoute::new(Route::Email, Channel::Email));
    deliver(&team.authority, &[&email], ts(CONFIRMED_AT));
    team.authority.set_clock(plus(D7, MINUTE));

    let (app, window) = open_window(&mut team.authority, Duration::from_hours(1), &email);
    wait_for("send the reminder due as it opened", || !email.sent().is_empty());
    let closing = Instant::now();
    close_window(&mut team.authority, app, window);
    assert!(closing.elapsed() < Duration::from_secs(10), "closing waited {:?} for the next pass", closing.elapsed());
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7()], "the due email, then the Authority email");
}

/// UC-03: a PDF of a searched folder can take minutes to read. The reminder goes out meanwhile.
#[test]
fn adr_0047_a_file_that_takes_long_to_index_holds_up_no_reminder() {
    let python = std::process::Command::new("python3").arg("--version").output();
    if !python.is_ok_and(|out| out.status.success()) || kotev_desktop::indexer::indexing_paused_on_battery() {
        eprintln!("SKIPPED: this test needs python3, and a PC that is not on its battery");
        return;
    }
    let mut team = Team::enrolled();
    open_tender(&team);
    let email = Arc::new(FakeRoute::new(Route::Email, Channel::Email));
    deliver(&team.authority, &[&email], ts(CONFIRMED_AT));
    let folder = team.root.path().join("Certificates");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("iso-9001.pdf"), "%PDF-1.7").unwrap();
    let asked = team.root.path().join("asked.jsonl");
    let worker =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/kotev-worker-client/tests/fixtures");
    let settings = serde_json::json!({
        "workpack_dir": team.authority.config().workpack_dir,
        "worker_program": "python3",
        "worker_args": [worker.join("fake_worker.py"), "until-told", asked],
    });
    std::fs::write(team.authority.data_dir.join("settings.json"), settings.to_string()).unwrap();
    team.authority.restart();
    team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();

    let (app, window) = open_window(&mut team.authority, Duration::from_millis(20), &email);
    team.authority.set_clock(plus(CONFIRMED_AT, MINUTE));
    wait_for("ask the worker for the PDF", || asked.exists());
    team.authority.set_clock(plus(D7, MINUTE));
    wait_for("send the reminder while the worker reads", || email.sent().len() == 2);
    std::fs::write(team.root.path().join("asked.jsonl.go"), "").unwrap();
    close_window(&mut team.authority, app, window);
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7()], "the due email, then the Authority email");
}

/// ADR-0047: a pass whose sync cannot reach the share still runs the due check.
#[test]
fn adr_0047_a_pass_whose_sync_cannot_reach_the_share_still_sends_the_due_reminder() {
    let mut team = Team::enrolled();
    open_tender(&team);
    let email = Arc::new(FakeRoute::new(Route::Email, Channel::Email));
    deliver(&team.authority, &[&email], ts(CONFIRMED_AT));
    team.authority.set_clock(plus(D7, MINUTE));
    let unmounted = team.root.path().join("share-not-mounted");
    team.authority.restart_with_workpack_dir(&unmounted);

    let (app, window) = open_window(&mut team.authority, Duration::from_hours(1), &email);
    wait_for("send the reminder while the share is gone", || !email.sent().is_empty());
    let status = app.sync_status().unwrap();
    close_window(&mut team.authority, app, window);
    assert!(!status.online, "the unmounted share is offline: {status:?}");
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7()], "the due email, then the Authority email");
}

/// ADR-0047: a pass whose sync fails still runs the due check.
#[test]
fn adr_0047_a_pass_whose_sync_fails_still_sends_the_due_reminder() {
    let mut team = Team::enrolled();
    open_tender(&team);
    let email = Arc::new(FakeRoute::new(Route::Email, Channel::Email));
    deliver(&team.authority, &[&email], ts(CONFIRMED_AT));
    team.authority.set_clock(plus(D7, MINUTE));
    // unshare -rn maps this process to uid 0, and root can still write a read-only directory.
    // A directory in place of local.json makes the sync's save fail for every uid.
    let path = team.authority.data_dir.join("local.json");
    let backup = team.authority.data_dir.join("local.json.bak");
    if path.exists() {
        std::fs::rename(&path, &backup).unwrap();
    }
    std::fs::create_dir(&path).unwrap();

    let (app, window) = open_window(&mut team.authority, Duration::from_hours(1), &email);
    wait_for("send the reminder after the sync failed", || !email.sent().is_empty());
    let pass = after_the_first_pass(&app);
    window.stop();
    assert!(Arc::try_unwrap(app).is_ok(), "the tick still holds the app");
    std::fs::remove_dir(&path).unwrap();
    if backup.exists() {
        std::fs::rename(&backup, &path).unwrap();
    }
    team.authority.restart();
    assert_eq!(pass.failure, Some(CommandError::new(ErrorCode::Unavailable)), "{pass:?}");
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7()], "the due email, then the Authority email");
}

fn after_the_first_pass(app: &App) -> PassView {
    wait_for("finish its first pass", || app.sync_status().unwrap().last_pass.is_some());
    app.sync_status().unwrap().last_pass.unwrap()
}

#[test]
fn adr_0049_what_the_windows_pass_found_is_readable_from_the_sync_status_afterwards() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let damaged = ObjectName::event(EventId::from_bytes([9; 32]));
    let folder = team.workpack_dir.join(workpack_id.to_string());
    std::fs::write(folder.join(damaged.as_str()), b"bytes no PC signed").unwrap();
    team.hse_lead.set_clock(ts("2027-02-02T09:00:00Z"));
    let email = Arc::new(FakeRoute::new(Route::Email, Channel::Email));

    let (app, window) = open_window(&mut team.hse_lead, Duration::from_hours(1), &email);
    let pass = after_the_first_pass(&app);
    close_window(&mut team.hse_lead, app, window);
    assert_eq!(pass.at, ts("2027-02-02T09:00:00Z"));
    assert!(pass.n_17, "the damaged file is refused: {pass:?}");
    assert_eq!(pass.failure, None);
    assert!(!folder.join(damaged.as_str()).exists(), "the damaged file is set aside");
}

#[test]
fn adr_0049_a_pass_that_failed_says_why_in_the_sync_status() {
    let team = Team::enrolled();
    let mut stranger = Pc::new(team.root.path(), "stranger", id(9), Role::DepartmentLead, &team.workpack_dir, 6);
    let email = Arc::new(FakeRoute::new(Route::Email, Channel::Email));

    let (app, window) = open_window(&mut stranger, Duration::from_hours(1), &email);
    let pass = after_the_first_pass(&app);
    close_window(&mut stranger, app, window);
    assert_eq!(pass.failure, Some(CommandError::new(ErrorCode::NotEnrolled)), "{pass:?}");
}

#[test]
fn adr_0047_while_the_window_is_open_it_syncs_and_sends_a_reminder_that_comes_due_once_on_time() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let email = Arc::new(FakeRoute::new(Route::Email, Channel::Email));
    let (app, window) = open_window(&mut team.authority, Duration::from_millis(20), &email);
    wait_for("plan the reminders", || !app.reminders(workpack_id).unwrap().is_empty());

    let annex = DocumentAdded {
        doc_id: id(7_200_009),
        file_name: text("Annex.pdf"),
        sha256: sha(99),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    };
    team.bid_manager.app().execute(workpack_id, EventBody::DocumentAdded(annex)).unwrap();
    team.bid_manager.app().sync().unwrap();
    let page = PageNo::new(1).unwrap();
    wait_for("pull the bid manager's document", || app.open_source(id(7_200_009), page).is_ok());

    team.authority.set_clock(plus(D7, MINUTE));
    wait_for("send the reminder that came due", || !email.sent().is_empty());
    let ten_more_passes_at_the_due_time = Duration::from_millis(200);
    std::thread::sleep(ten_more_passes_at_the_due_time);
    close_window(&mut team.authority, app, window);
    assert_eq!(email.sent(), [email_at_d7(), email_at_d7()], "the due email and the Authority email, each once");
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    let sent = rows.iter().find(|r| r.status == NotificationStatus::Sent).unwrap();
    let logged = team.authority.app().reminder_log(sent.notification_id).unwrap();
    assert!(!logged[0].late, "sent on time");
}

#[test]
fn n_01_the_authority_pc_sends_the_bid_manager_reminder_after_both_pcs_save_addresses() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority
        .app()
        .save_notification_settings_view(Some("authority@example.org"), None, None, "Africa/Lagos", false)
        .unwrap();
    team.bid_manager
        .app()
        .save_notification_settings_view(Some("bid@example.org"), None, None, "Africa/Lagos", true)
        .unwrap();
    let shared =
        std::fs::read_to_string(team.workpack_dir.join(format!("alert-address-{}.json", team.bid_manager.key_id)))
            .unwrap();
    assert!(
        !shared.contains("bid@example.org"),
        "the shared folder must not hold the Bid Manager address in the clear"
    );
    team.sync_all();

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email)];
    team.authority.app().deliver_due(&routes, &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let sent = team.authority.app().deliver_due(&routes, &Addresses::new(), plus(SLOTS[0], MINUTE)).unwrap();

    let recipients: Vec<_> = email.sent().into_iter().map(|(address, _)| address).collect();
    assert!(
        recipients.iter().any(|address| address == "authority@example.org"),
        "the Authority reminder must use the address saved on the Authority PC: {recipients:?}"
    );
    assert!(
        recipients.iter().any(|address| address == "bid@example.org"),
        "the opted-in Bid Manager reminder must leave the Authority PC: {recipients:?}"
    );
    assert!(
        sent.iter().any(|delivery| delivery.channel == Channel::Email && delivery.outcome.is_ok()),
        "at least one email reminder must be recorded as sent on {workpack_id}"
    );
}

#[test]
fn n_01_every_bid_manager_who_wants_the_reminders_gets_them_until_they_leave() {
    let mut team = Team::enrolled();
    open_tender(&team);
    let second = Pc::new(team.root.path(), "second-manager", id(9), Role::BidManager, &team.workpack_dir, 9);
    team.listed.devices.push(DirectoryEntry {
        device: second.app().device_public().unwrap(),
        key_id: second.key_id,
        role: second.role,
        status: DeviceStatus::Active,
    });
    let directory = sign_next(team.authority.app(), &mut team.listed);
    let code = team.authority.app().fingerprint_code().unwrap();
    second.app().enrol(&directory, &code, RePin::Refuse).unwrap();
    team.sync_all();
    for (pc, address) in [(&team.bid_manager, "first@example.org"), (&second, "second@example.org")] {
        pc.app().save_notification_settings_view(Some(address), None, None, "Africa/Lagos", true).unwrap();
    }
    // A lead may hold an address too, and gets no reminder of the deadline by it.
    let lead = team.hse_lead.app();
    lead.save_notification_settings_view(Some("lead@example.org"), None, None, "Africa/Lagos", true).unwrap();

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email)];
    let sent_until = |at: UtcMillis| {
        let before = email.sent().len();
        team.authority.app().deliver_due(&routes, &Addresses::new(), at).unwrap();
        email.sent().split_off(before).into_iter().map(|(address, _)| address).collect::<BTreeSet<_>>()
    };
    assert_eq!(sent_until(ts(CONFIRMED_AT)), BTreeSet::new());
    let both = BTreeSet::from(["first@example.org".to_owned(), "second@example.org".to_owned()]);
    assert_eq!(sent_until(plus(SLOTS[0], MINUTE)), both);

    let first = team.listed.devices.iter_mut().find(|entry| entry.key_id == team.bid_manager.key_id).unwrap();
    first.status = DeviceStatus::Inactive;
    sign_next(team.authority.app(), &mut team.listed);
    assert_eq!(sent_until(plus(SLOTS[1], MINUTE)), BTreeSet::from(["second@example.org".to_owned()]));
}

#[test]
fn n_01_a_successor_on_the_same_key_does_not_leave_the_reminders_with_whoever_had_it_before() {
    let team = Team::enrolled();
    open_tender(&team);
    let authority = team.authority.app();
    let key = team.bid_manager.key_id;
    let save = |pc: &Pc, address| {
        pc.app().save_notification_settings_view(Some(address), None, None, "Europe/London", true).unwrap();
    };
    save(&team.bid_manager, "before@example.org");
    let email = FakeRoute::new(Route::Email, Channel::Email);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email)];
    let sent_until = |at: UtcMillis| {
        let before = email.sent().len();
        authority.deliver_due(&routes, &Addresses::new(), at).unwrap();
        email.sent().split_off(before).into_iter().map(|(address, _)| address).collect::<Vec<_>>()
    };
    assert_eq!(sent_until(ts(CONFIRMED_AT)), Vec::<String>::new());
    assert_eq!(sent_until(plus(SLOTS[0], MINUTE)), ["before@example.org"]);

    authority.key_ring_view().unwrap();
    authority.reassign_key_view(&key.to_string(), "Successor").unwrap();
    let successor = Pc::new(team.root.path(), "next-manager", key, Role::BidManager, &team.workpack_dir, 9);
    let public = successor.app().this_pc().unwrap();
    let as_key = Some(key.to_string());
    authority
        .add_directory_device_view(
            &public.public_keys,
            as_key.as_deref(),
            None,
            "bid_manager",
            &public.fingerprint_code,
        )
        .unwrap();
    assert!(sent_until(plus(SLOTS[1], MINUTE)).is_empty(), "the one who left still gets the reminders");

    let directory = authority.sign_directory_view().unwrap();
    let code = authority.fingerprint_code().unwrap();
    successor.app().enrol(&directory.signed, &code, RePin::Refuse).unwrap();
    save(&successor, "after@example.org");
    // The PC of the one who left may still reach the folder. It does not put its own address back.
    authority.sync().unwrap();
    team.bid_manager.app().sync().unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    assert_eq!(sent_until(plus(SLOTS[1], 2 * MINUTE)), Vec::<String>::new());
    assert_eq!(sent_until(plus(SLOTS[2], MINUTE)), ["after@example.org"]);
}

#[test]
fn n_01_a_way_that_a_bid_manager_does_not_use_sends_the_authority_nothing_more() {
    let team = Team::enrolled();
    open_tender(&team);
    let authority = team.authority.app();
    for (pc, address) in [(&team.authority, "authority@example.org"), (&team.bid_manager, "bid@example.org")] {
        pc.app().save_notification_settings_view(Some(address), Some("topic"), None, "Africa/Lagos", true).unwrap();
    }
    let quiet = FakeRoute::new(Route::Push, Channel::Push);
    authority.deliver_due(&[(Route::Push, &quiet)], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    assert!(quiet.sent().is_empty(), "planned, and not due");
    // From now on the Bid Manager uses email alone.
    let bid_manager = team.bid_manager.app();
    bid_manager.save_notification_settings_view(Some("bid@example.org"), None, None, "Europe/London", true).unwrap();
    let email = FakeRoute::new(Route::Email, Channel::Email);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email), (Route::Push, &push)];
    authority.deliver_due(&routes, &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    authority.deliver_due(&routes, &Addresses::new(), plus(SLOTS[0], MINUTE)).unwrap();
    let mut sent: Vec<_> = email.sent().into_iter().map(|(address, _)| address).collect();
    sent.sort();
    assert_eq!(sent, ["authority@example.org", "bid@example.org"], "one email each");
    assert_eq!(push.sent().len(), 1, "the Authority alone uses push");
    // Each reminder names the clock of the one who gets it.
    let zones: BTreeSet<_> = authority
        .alerts_delivery(authority.workpacks().unwrap()[0])
        .unwrap()
        .schedule
        .into_iter()
        .map(|row| (row.recipient_role == Role::BidManager, row.recipient_tz.as_str().to_owned()))
        .collect();
    assert_eq!(zones, BTreeSet::from([(false, "Africa/Lagos".to_owned()), (true, "Europe/London".to_owned())]));
}

/// The PC stopped while a push was out, so nobody knows whether it left. Meanwhile the Bid Manager took the address away.
#[test]
fn n_01_a_send_that_never_ended_is_cancelled_when_its_address_is_gone() {
    let team = Team::enrolled();
    open_tender(&team);
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let save = |app: &App, address, topic| {
        app.save_notification_settings_view(Some(address), topic, None, "Africa/Lagos", true).unwrap();
    };
    save(authority, "authority@example.org", None);
    save(bid_manager, "bid@example.org", Some("topic"));
    authority.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let push = FakeRoute::scripted(Route::Push, Channel::Push, [Answer::Crash]);
    let sending = || authority.deliver_due(&[(Route::Push, &push)], &Addresses::new(), plus(SLOTS[0], MINUTE));
    assert!(catch_unwind(AssertUnwindSafe(sending)).is_err(), "the PC stopped");
    save(bid_manager, "bid@example.org", None);

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email), (Route::Push, &push)];
    let sent = authority.deliver_due(&routes, &Addresses::new(), plus(SLOTS[0], 30 * MINUTE)).unwrap();
    assert_eq!(push.sent(), [], "nobody uses it any more");
    assert!(sent.iter().all(|delivery| delivery.outcome != Err(NO_ROUTE)), "{sent:?}");
    let to_authority = email.sent().into_iter().filter(|(address, _)| address == "authority@example.org").count();
    assert!(to_authority <= 1, "no second copy for a way that nobody uses");
}

#[test]
fn n_01_an_address_that_did_not_reach_the_folder_reaches_it_later() {
    let team = Team::enrolled();
    open_tender(&team);
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let save = |address| {
        bid_manager.save_notification_settings_view(Some(address), None, None, "Africa/Lagos", true).unwrap();
    };
    save("old@example.org");
    let path = team.workpack_dir.join(format!("alert-address-{}.json", team.bid_manager.key_id));
    let old = std::fs::read(&path).unwrap();
    team.set_clocks("2027-02-02T09:00:00Z");
    save("new@example.org");
    let latest: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    // The folder was out of reach, so it still holds the old address. Nor can somebody put the old one back as the new.
    let mut renamed: serde_json::Value = serde_json::from_slice(&old).unwrap();
    renamed["saved_at"] = latest["saved_at"].clone();
    for left_behind in [old, serde_json::to_vec(&renamed).unwrap()] {
        std::fs::write(&path, &left_behind).unwrap();
        bid_manager.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
        assert_ne!(std::fs::read(&path).unwrap(), left_behind);
    }
    let email = FakeRoute::new(Route::Email, Channel::Email);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email)];
    authority.deliver_due(&routes, &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    authority.deliver_due(&routes, &Addresses::new(), plus(SLOTS[0], MINUTE)).unwrap();
    let recipients: Vec<_> = email.sent().into_iter().map(|(address, _)| address).collect();
    assert_eq!(recipients, ["new@example.org"]);
}

#[test]
fn n_01_an_old_address_file_that_somebody_puts_back_is_not_read_again() {
    let team = Team::enrolled();
    open_tender(&team);
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let save = |address| {
        bid_manager.save_notification_settings_view(Some(address), None, None, "Africa/Lagos", true).unwrap();
    };
    let path = team.workpack_dir.join(format!("alert-address-{}.json", team.bid_manager.key_id));
    save("old@example.org");
    let old = std::fs::read(&path).unwrap();
    // The clock of the Bid Manager goes back between the two.
    team.set_clocks("2027-01-20T09:00:00Z");
    save("new@example.org");
    let read = || {
        authority.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
        authority.notification_addresses().unwrap()[&(team.bid_manager.key_id, Channel::Email)].clone()
    };
    assert_eq!(read(), "new@example.org");
    std::fs::write(team.workpack_dir.join("alert-address-copy.json"), &old).unwrap();
    assert_eq!(read(), "new@example.org", "under another name");
    std::fs::write(&path, old).unwrap();
    assert_eq!(read(), "new@example.org", "in the place of the latest one");
}

/// The Authority's PC sends the standby every address it knows, and it may not have read the latest one.
#[test]
fn n_01_the_standby_does_not_take_its_own_address_back_from_an_older_copy() {
    let team = Team::enrolled();
    let (authority, standby) = (team.authority.app(), team.bid_manager.app());
    name_bid_manager_standby(&team);
    let pass = |app: &App| app.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let own = |app: &App| {
        app.notification_addresses().unwrap().get(&(team.bid_manager.key_id, Channel::Email)).cloned().unwrap()
    };
    let save = |address, at| {
        team.set_clocks(at);
        standby.save_notification_settings_view(Some(address), None, None, "Africa/Lagos", true).unwrap();
    };
    save("old@example.org", "2027-06-01T09:00:00Z");
    pass(authority);
    save("new@example.org", "2027-06-01T10:00:00Z");
    for _ in 0..2 {
        pass(standby);
        assert_eq!(own(standby), "new@example.org");
    }
    pass(authority);
    assert_eq!(own(authority), "new@example.org");
}

/// The clock of the new PC is behind the time at which the old one saved.
#[test]
fn n_01_a_new_pc_for_a_key_leaves_its_own_address_in_place_of_the_old_one() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let key = team.bid_manager.key_id;
    let save = |pc: &Pc, address| {
        pc.app().save_notification_settings_view(Some(address), None, None, "Africa/Lagos", true).unwrap();
    };
    let read = || {
        authority.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
        authority.notification_addresses().unwrap().get(&(key, Channel::Email)).cloned()
    };
    team.set_clocks("2027-06-01T09:00:00Z");
    save(&team.bid_manager, "old@example.org");
    assert_eq!(read().as_deref(), Some("old@example.org"));

    let next = Pc::new(team.root.path(), "next-pc", key, Role::BidManager, &team.workpack_dir, 9);
    let public = next.app().this_pc().unwrap();
    let as_key = Some(key.to_string());
    let (keys, code) = (&public.public_keys, &public.fingerprint_code);
    authority.add_directory_device_view(keys, as_key.as_deref(), None, "bid_manager", code).unwrap();
    assert_eq!(read(), None, "nobody holds the old PC any more");
    let directory = authority.sign_directory_view().unwrap();
    next.app().enrol(&directory.signed, &authority.fingerprint_code().unwrap(), RePin::Refuse).unwrap();
    save(&next, "new@example.org");
    assert_eq!(read().as_deref(), Some("new@example.org"));
}

/// The window's pass runs while the Authority lists a new PC for the key. A pass that began before must not write the old
/// address back afterwards. Both start together in every round, and without the lock that both take the test fails.
#[test]
fn n_01_a_pass_that_overlaps_the_change_of_a_pc_does_not_bring_the_old_address_back() {
    let team = Team::enrolled();
    let authority = team.authority.app();
    let key = team.bid_manager.key_id;
    let save = |pc: &Pc| {
        pc.app().save_notification_settings_view(Some("old@example.org"), None, None, "Africa/Lagos", true).unwrap();
    };
    let pass = || authority.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let known = || authority.notification_addresses().unwrap().contains_key(&(key, Channel::Email));
    team.set_clocks("2027-06-01T09:00:00Z");
    save(&team.bid_manager);
    for round in 0..4 {
        pass();
        assert!(known(), "round {round}");
        let next = Pc::new(
            team.root.path(),
            &format!("next-pc-{round}"),
            key,
            Role::BidManager,
            &team.workpack_dir,
            20 + round,
        );
        let public = next.app().this_pc().unwrap();
        let (start, is_listed) = (Barrier::new(2), AtomicBool::new(false));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                // At least one pass, also when the listing is done first.
                loop {
                    pass();
                    if is_listed.load(Ordering::Relaxed) {
                        break;
                    }
                }
            });
            let (keys, code) = (&public.public_keys, &public.fingerprint_code);
            let as_key = key.to_string();
            start.wait();
            let listed = authority.add_directory_device_view(keys, Some(&as_key), None, "bid_manager", code);
            is_listed.store(true, Ordering::Relaxed);
            listed.unwrap();
        });
        assert!(!known(), "round {round}: a pass wrote the old address back");
        let directory = authority.sign_directory_view().unwrap();
        next.app().enrol(&directory.signed, &authority.fingerprint_code().unwrap(), RePin::Refuse).unwrap();
        save(&next);
    }
}

#[test]
fn n_01_a_tampered_bid_manager_address_file_is_not_used() {
    let team = Team::enrolled();
    open_tender(&team);
    team.authority
        .app()
        .save_notification_settings_view(Some("authority@example.org"), None, None, "Africa/Lagos", false)
        .unwrap();
    team.bid_manager
        .app()
        .save_notification_settings_view(Some("bid@example.org"), None, None, "Africa/Lagos", true)
        .unwrap();
    let path = team.workpack_dir.join(format!("alert-address-{}.json", team.bid_manager.key_id));
    let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["signature"] = serde_json::Value::String("A".repeat(88));
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email)];
    team.authority.app().deliver_due(&routes, &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    team.authority.app().deliver_due(&routes, &Addresses::new(), plus(SLOTS[0], MINUTE)).unwrap();
    let recipients: Vec<_> = email.sent().into_iter().map(|(address, _)| address).collect();
    assert!(
        recipients.iter().any(|address| address == "authority@example.org"),
        "the Authority reminder still leaves: {recipients:?}"
    );
    assert!(
        recipients.iter().all(|address| address != "bid@example.org"),
        "a tampered Bid Manager address must not be used: {recipients:?}"
    );
}

#[test]
fn n_01_the_authority_saves_reminder_routes_without_returning_the_password() {
    let team = Team::enrolled();
    let saved = team
        .authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            smtp_host: Some("smtp.example.org".to_owned()),
            smtp_port: Some(587),
            smtp_user: Some("alerts".to_owned()),
            smtp_pass: Some("secret-pass".to_owned()),
            smtp_from: Some("alerts@example.org".to_owned()),
            ntfy_url: Some("https://ntfy.example.org".to_owned()),
            ntfy_token: Some("token".to_owned()),
            sms_url: Some("http://192.168.1.20:8080".to_owned()),
            sms_user: Some("sms".to_owned()),
            sms_pass: Some("sms-pass".to_owned()),
            modem_port: None,
            sms_order: None,
        })
        .unwrap();
    assert_eq!(saved.smtp_host.as_deref(), Some("smtp.example.org"));
    assert!(saved.smtp_password_set);
    assert!(saved.ntfy_token_set);
    assert!(saved.sms_password_set);
    let routes = team.authority.app().configured_notification_routes();
    assert!(routes.iter().any(|(route, _)| *route == Route::Email));
    assert!(routes.iter().any(|(route, _)| *route == Route::Push));
    assert!(routes.iter().any(|(route, _)| *route == Route::SmsAndroid));
    let error = team.hse_lead.app().notification_routes_view().unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAllowed);
    let missing = team.authority.app().test_notification_route_view("fax").unwrap_err();
    assert_eq!(missing.code, ErrorCode::Invalid);
}

#[test]
fn n_01_the_authority_test_send_reaches_the_saved_push_route() {
    let team = Team::enrolled();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut headers = Vec::new();
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            headers.push(header.to_owned());
        }
        let length = headers
            .iter()
            .find(|header| header.to_ascii_lowercase().starts_with("content-length:"))
            .and_then(|header| header.split_once(':'))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let reply = r#"{"id":"testSend1"}"#;
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        )
        .unwrap();
        (line, headers, String::from_utf8(body).unwrap())
    });
    team.authority.app().save_notification_settings_view(None, Some(PUSH), None, "Africa/Lagos", false).unwrap();
    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            ntfy_url: Some(base),
            ntfy_token: Some("token".to_owned()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    assert!(team.authority.app().test_notification_route_view("push").unwrap());
    let (request_line, headers, body) = server.join().unwrap();
    assert!(request_line.starts_with("POST /authority-phone-token "), "{request_line}");
    assert!(
        headers.iter().any(|header| header.eq_ignore_ascii_case("authorization: Bearer token")),
        "the saved ntfy token must leave with the test send: {headers:?}"
    );
    assert!(body.contains("KotevIQ route check"), "{body}");
}

#[derive(Debug)]
struct NtfyCall {
    method: String,
    path: String,
    headers: Vec<String>,
}

fn ntfy_standin() -> (String, Arc<Mutex<Vec<NtfyCall>>>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let recorded = calls.clone();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).ok();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let mut headers = Vec::new();
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).unwrap();
                        if header == "\r\n" || header.is_empty() {
                            break;
                        }
                        headers.push(header);
                    }
                    let length = headers
                        .iter()
                        .find(|header| header.to_ascii_lowercase().starts_with("content-length:"))
                        .and_then(|header| header.split_once(':'))
                        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    let mut body = vec![0; length];
                    if length > 0 {
                        reader.read_exact(&mut body).unwrap();
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_owned();
                    let path = parts.next().unwrap_or("").to_owned();
                    recorded.lock().unwrap().push(NtfyCall { method, path, headers });
                    let reply = r#"{"id":"staged1"}"#;
                    let mut stream = stream;
                    write!(
                        stream,
                        "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    )
                    .unwrap();
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (base, calls, server)
}

fn header_value<'a>(headers: &'a [String], name: &str) -> Option<&'a str> {
    headers.iter().find_map(|header| {
        let (key, value) = header.split_once(':')?;
        key.eq_ignore_ascii_case(name).then_some(value.trim())
    })
}

#[test]
fn n_01_a_tick_stages_push_copies_on_ntfy_and_writes_the_calendar() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (base, calls, _server) = ntfy_standin();
    team.authority.app().save_notification_settings_view(None, Some(PUSH), None, "Africa/Lagos", false).unwrap();
    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            ntfy_url: Some(base),
            ntfy_token: Some("token".to_owned()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();

    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();

    let recorded = calls.lock().unwrap();
    let posts: Vec<_> = recorded.iter().filter(|call| call.method == "POST").collect();
    assert_eq!(posts.len(), 5, "one staged push copy per N-01 slot: {posts:?}");
    assert!(posts.iter().all(|call| call.path == format!("/{PUSH}")), "{posts:?}");
    assert!(posts.iter().all(|call| header_value(&call.headers, "x-delay").is_some()), "{posts:?}");
    assert!(posts.iter().all(|call| header_value(&call.headers, "x-sequence-id").is_some()), "{posts:?}");
    drop(recorded);

    let calendar = team.authority.data_dir.join("calendars").join(format!("{workpack_id}.ics"));
    let ics = std::fs::read_to_string(&calendar).unwrap();
    assert!(ics.contains("BEGIN:VCALENDAR"), "{ics}");
    assert!(ics.contains("SEQUENCE:0"), "{ics}");

    let live = team.authority.app().staged_triggers(workpack_id).unwrap();
    assert_eq!(live.iter().filter(|row| row.kind == StagedKind::Ntfy).count(), 5, "{live:?}");
    assert_eq!(live.iter().filter(|row| row.kind == StagedKind::Ics).count(), 1, "{live:?}");
}

/// The pushes wait on the server. Only their own topic takes them back, and the address may be gone by then.
#[test]
fn n_01_the_pushes_of_a_bid_manager_go_with_the_address_and_with_the_key() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (base, calls, _server) = ntfy_standin();
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    let routes = NotificationRoutesInput {
        ntfy_url: Some(base),
        ntfy_token: Some("token".to_owned()),
        ..NotificationRoutesInput::default()
    };
    authority.save_notification_routes_view(&routes).unwrap();
    let use_topic = |topic| {
        bid_manager.save_notification_settings_view(Some("b@example.org"), topic, None, "Africa/Lagos", true).unwrap();
    };
    let waiting = || {
        authority.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
        let live = authority.staged_triggers(workpack_id).unwrap();
        live.into_iter().filter(|copy| copy.kind == StagedKind::Ntfy).map(|copy| copy.external_ref).collect::<Vec<_>>()
    };
    let taken_back = |topic: &str| {
        let on_topic = |call: &&NtfyCall| call.method == "DELETE" && call.path.starts_with(&format!("/{topic}/"));
        calls.lock().unwrap().iter().filter(on_topic).count()
    };
    use_topic(Some("old-topic"));
    assert_eq!(waiting().len(), 5);
    use_topic(Some("new-topic"));
    let moved = waiting();
    assert!(moved.len() == 5 && moved.iter().all(|copy| copy.ends_with(" new-topic")), "{moved:?}");
    assert_eq!(taken_back("old-topic"), 5);
    use_topic(None);
    assert_eq!((waiting(), taken_back("new-topic")), (Vec::new(), 5));

    use_topic(Some("last-topic"));
    assert_eq!(waiting().len(), 5, "an address that is back is planned for again");
    authority.key_ring_view().unwrap();
    authority.revoke_key_view(&team.bid_manager.key_id.to_string()).unwrap();
    assert_eq!((waiting(), taken_back("last-topic")), (Vec::new(), 5));
    let known = authority.notification_addresses().unwrap();
    assert!(known.keys().all(|(key, _)| *key != team.bid_manager.key_id), "{known:?}");
}

/// The key ring is saved before the directory. This is a PC on which the second step failed.
#[test]
fn n_01_a_withdrawn_pc_gets_no_reminder_although_the_directory_still_lists_it() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    bid_manager
        .save_notification_settings_view(Some("b@example.org"), Some("their-topic"), None, "Africa/Lagos", true)
        .unwrap();
    let is_known = || {
        authority.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
        let known = authority.notification_addresses().unwrap();
        known.keys().any(|(key, _)| *key == team.bid_manager.key_id)
    };
    assert!(is_known());

    authority.key_ring_view().unwrap();
    let path = team.authority.data_dir.join("key-ring.json");
    let mut ring: KeyRing = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let change = ring.revoke(team.bid_manager.key_id, ts(CONFIRMED_AT)).unwrap();
    assert!(change.removed_device.is_some());
    std::fs::write(&path, serde_json::to_vec(&ring).unwrap()).unwrap();
    assert!(!is_known(), "the file that the PC left in the shared folder is not read again");
    std::fs::write(&path, b"{").unwrap();
    assert!(!is_known(), "a key ring that cannot be read withdraws nobody, so no address comes in");
    std::fs::write(path.with_file_name("key-ring.accepted"), b"accepted\n").unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(!is_known(), "nor does one while the key ring that this PC had is gone");
    let rows = authority.reminders(workpack_id).unwrap();
    let theirs =
        rows.iter().filter(|row| row.slot.recipient == team.bid_manager.key_id && row.slot.channel != Channel::InApp);
    assert!(theirs.clone().all(|row| row.status == NotificationStatus::Cancelled), "{:?}", theirs.collect::<Vec<_>>());
}

#[test]
fn n_01_a_pc_that_is_no_longer_the_standby_forgets_the_addresses_and_the_accounts() {
    let team = Team::enrolled();
    open_tender(&team);
    let (authority, bid_manager) = (team.authority.app(), team.bid_manager.app());
    for (app, address) in [(authority, "authority@example.org"), (bid_manager, "bid@example.org")] {
        app.save_notification_settings_view(Some(address), None, None, "Africa/Lagos", true).unwrap();
    }
    let routes = NotificationRoutesInput { ntfy_token: Some("token".to_owned()), ..NotificationRoutesInput::default() };
    authority.save_notification_routes_view(&routes).unwrap();
    let known = || bid_manager.notification_addresses().unwrap().into_values().collect::<BTreeSet<_>>();
    let accounts = || {
        let secret = team.bid_manager.secrets.load(SecretName::NotificationSecrets).unwrap();
        (secret.is_some(), team.bid_manager.data_dir.join("notification-routes.json").exists())
    };
    name_bid_manager_standby(&team);
    assert_eq!(known(), BTreeSet::from(["authority@example.org".to_owned(), "bid@example.org".to_owned()]));
    assert_eq!(accounts(), (true, true));
    authority.set_standby_pc_view(None).unwrap();
    bid_manager.deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    assert_eq!(known(), BTreeSet::from(["bid@example.org".to_owned()]));
    assert_eq!(accounts(), (false, false));
}

#[test]
fn e_02_a_moved_deadline_withdraws_every_staged_ntfy_copy() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (base, calls, _server) = ntfy_standin();
    team.authority.app().save_notification_settings_view(None, Some(PUSH), None, "Africa/Lagos", false).unwrap();
    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            ntfy_url: Some(base),
            ntfy_token: Some("token".to_owned()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let before: Vec<String> = team
        .authority
        .app()
        .staged_triggers(workpack_id)
        .unwrap()
        .into_iter()
        .filter(|row| row.kind == StagedKind::Ntfy)
        .map(|row| row.external_ref.split_once(' ').unwrap().0.to_owned())
        .collect();
    assert_eq!(before.len(), 5, "{before:?}");

    let moved = Deadline { at: ts("2027-03-24T15:00:00Z"), tz: tz("Africa/Lagos") };
    team.authority
        .app()
        .execute(
            workpack_id,
            EventBody::DeadlineChanged(DeadlineChanged { change_id: id(42), deadline: moved, source_doc_id: None }),
        )
        .unwrap();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts("2027-02-02T09:00:00Z")).unwrap();

    let recorded = calls.lock().unwrap();
    for sequence in &before {
        assert!(
            recorded.iter().any(|call| call.method == "DELETE" && call.path == format!("/{PUSH}/{sequence}")),
            "moved deadline must withdraw {sequence}: {recorded:?}"
        );
    }
    drop(recorded);

    let live = team.authority.app().staged_triggers(workpack_id).unwrap();
    let live_ntfy: Vec<_> =
        live.iter().filter(|row| row.kind == StagedKind::Ntfy).map(|row| row.external_ref.as_str()).collect();
    assert_eq!(live_ntfy.len(), 5, "{live_ntfy:?}");
    let is_old = |copy: &str| before.iter().any(|sequence| copy.starts_with(sequence.as_str()));
    assert!(!live_ntfy.iter().any(|copy| is_old(copy)), "old copies stay withdrawn: {live_ntfy:?}");

    let ics =
        std::fs::read_to_string(team.authority.data_dir.join("calendars").join(format!("{workpack_id}.ics"))).unwrap();
    assert!(ics.contains("SEQUENCE:1"), "{ics}");
}

#[test]
fn fr_32_the_authority_switches_sms_on_for_the_last_72_hours() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    assert!(
        !team.authority.app().sms_enabled_view().unwrap().enabled,
        "SMS stays off until the Authority switches it on"
    );
    let refused = team.hse_lead.app().set_sms_enabled_view(true).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);

    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let before = team.authority.app().reminders(workpack_id).unwrap();
    assert!(
        before.iter().all(|row| row.slot.channel != Channel::Sms),
        "SMS stays unplanned while the switch is off: {before:#?}"
    );

    let saved = team.authority.app().set_sms_enabled_view(true).unwrap();
    assert!(saved.enabled);
    assert!(team.authority.app().sms_enabled_view().unwrap().enabled);

    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let planned = team.authority.app().reminders(workpack_id).unwrap();
    assert!(
        planned.iter().any(|row| row.slot.channel == Channel::Sms),
        "SMS is planned once the Authority switches it on: {planned:#?}"
    );

    let sent = team.authority.app().deliver_due(&[], &Addresses::new(), plus(SLOTS[2], MINUTE)).unwrap();
    assert!(
        sent.iter().any(|delivery| delivery.channel == Channel::Sms),
        "SMS joins from D-3 once the Authority switches it on: {sent:#?}"
    );
}

#[cfg(unix)]
struct ChildGuard(std::process::Child);

#[cfg(unix)]
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
fn pty_modem(received: &std::path::Path) -> (String, ChildGuard) {
    pty_modem_with_csq(received, "18,99")
}

#[cfg(unix)]
#[test]
fn route_b_a_due_sms_leaves_through_the_saved_modem_port() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let received = team.authority.data_dir.join("modem-received.txt");
    let (port, _modem) = pty_modem(&received);
    team.authority
        .app()
        .save_notification_settings_view(None, None, Some("+2348012345678"), "Africa/Lagos", false)
        .unwrap();
    team.authority.app().set_sms_enabled_view(true).unwrap();
    let saved = team
        .authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            modem_port: Some(port.clone()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    assert_eq!(saved.modem_port.as_deref(), Some(port.as_str()));
    assert!(
        team.authority.app().configured_notification_routes().iter().any(|(route, _)| *route == Route::SmsModem),
        "saving a modem port must build SMS route B"
    );

    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let routes = team.authority.app().configured_notification_routes();
    let route_refs: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
    let sent = team.authority.app().deliver_due(&route_refs, &Addresses::new(), plus(SLOTS[2], MINUTE)).unwrap();
    let sms = sent.iter().find(|delivery| delivery.channel == Channel::Sms).expect("D-3 SMS");
    assert!(sms.outcome.is_ok(), "the due SMS must leave through the modem: {sms:#?}");
    let logged = team.authority.app().reminder_log(sms.notification_id).unwrap();
    assert_eq!(logged[0].route.as_deref(), Some("sms_modem"));
    let body = std::fs::read_to_string(&received).unwrap();
    assert!(body.contains("Action needed in KotevIQ"), "{body}");
    assert!(body.contains("Gas Pipeline EPC"), "{body}");
    let _ = workpack_id;
}

fn android_gateway_standin() -> (String, thread::JoinHandle<(String, Vec<String>, String)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        loop {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut headers = Vec::new();
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                let header = header.trim_end();
                if header.is_empty() {
                    break;
                }
                headers.push(header.to_owned());
            }
            let length = headers
                .iter()
                .find(|header| header.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|header| header.split_once(':'))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let mut body = vec![0; length];
            if length > 0 {
                reader.read_exact(&mut body).unwrap();
            }
            let mut stream = stream;
            if line.starts_with("GET /health ") {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                continue;
            }
            let reply = r#"{"id":"smsA1"}"#;
            write!(
                stream,
                "HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
            return (line, headers, String::from_utf8(body).unwrap());
        }
    });
    (base, server)
}

#[test]
fn route_a_a_due_sms_leaves_through_the_saved_android_gateway() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let (base, server) = android_gateway_standin();
    team.authority
        .app()
        .save_notification_settings_view(None, None, Some("+2348012345678"), "Africa/Lagos", false)
        .unwrap();
    team.authority.app().set_sms_enabled_view(true).unwrap();
    let saved = team
        .authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            sms_url: Some(base.clone()),
            sms_user: Some("sms".to_owned()),
            sms_pass: Some("sms-pass".to_owned()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    assert_eq!(saved.sms_url.as_deref(), Some(base.as_str()));
    assert!(
        team.authority.app().configured_notification_routes().iter().any(|(route, _)| *route == Route::SmsAndroid),
        "saving an Android gateway must build SMS route A"
    );

    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let routes = team.authority.app().configured_notification_routes();
    let route_refs: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
    let sent = team.authority.app().deliver_due(&route_refs, &Addresses::new(), plus(SLOTS[2], MINUTE)).unwrap();
    let sms = sent.iter().find(|delivery| delivery.channel == Channel::Sms).expect("D-3 SMS");
    assert!(sms.outcome.is_ok(), "the due SMS must leave through the Android gateway: {sms:#?}");
    let logged = team.authority.app().reminder_log(sms.notification_id).unwrap();
    assert_eq!(logged[0].route.as_deref(), Some("sms_android"));
    let (request_line, headers, body) = server.join().unwrap();
    assert!(request_line.starts_with("POST /message "), "{request_line}");
    assert!(
        headers.iter().any(|header| header.to_ascii_lowercase().starts_with("authorization: basic ")),
        "the saved gateway password must leave as Basic authentication: {headers:?}"
    );
    assert!(body.contains("+2348012345678"), "{body}");
    assert!(body.contains("Action needed in KotevIQ"), "{body}");
    assert!(body.contains("Gas Pipeline EPC"), "{body}");
    let _ = workpack_id;
}

#[test]
fn standby_a_bid_manager_pc_does_not_send_a_due_email_at_its_scheduled_time() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.sync_all();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email)];
    let sent =
        team.bid_manager.app().deliver_due(&routes, &addresses(&team.authority), plus(SLOTS[0], MINUTE)).unwrap();
    assert!(
        email.sent().is_empty(),
        "only the Authority PC sends a due email at its scheduled time: {:?}",
        email.sent()
    );
    assert!(
        sent.iter().all(|delivery| delivery.channel != Channel::Email),
        "the Bid Manager PC must not record a due email send at the scheduled time: {sent:#?}"
    );

    let authority_email = FakeRoute::new(Route::Email, Channel::Email);
    let authority_routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &authority_email)];
    team.authority.app().deliver_due(&authority_routes, &addresses(&team.authority), plus(SLOTS[0], MINUTE)).unwrap();
    assert!(
        !authority_email.sent().is_empty(),
        "the Authority PC still sends the due email at its scheduled time: {:?}",
        authority_email.sent()
    );
    let _ = workpack_id;
}

#[test]
fn standby_the_authority_names_a_second_pc() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.sync_all();
    assert_eq!(
        team.authority.app().standby_pc_view().unwrap().device_id,
        None,
        "no second PC is named until the Authority names one"
    );
    let named = team.bid_manager.app().device_id();
    let refused = team.hse_lead.app().set_standby_pc_view(Some(named)).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);

    let saved = team.authority.app().set_standby_pc_view(Some(named)).unwrap();
    assert_eq!(saved.device_id, Some(named));
    assert_eq!(team.authority.app().standby_pc_view().unwrap().device_id, Some(named));

    team.sync_all();
    assert_eq!(
        team.bid_manager.app().standby_pc_view().unwrap().device_id,
        Some(named),
        "the named PC must see that the Authority named it"
    );
    let _ = workpack_id;
}

fn name_bid_manager_standby(team: &Team) {
    let named = team.bid_manager.app().device_id();
    team.authority.app().set_standby_pc_view(Some(named)).unwrap();
    team.sync_all();
    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    team.bid_manager.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    team.hse_lead.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
}

#[test]
fn standby_the_named_pc_sends_a_due_email_after_15_minutes_with_no_authority_attempt() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.sync_all();
    name_bid_manager_standby(&team);

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email), (Route::Push, &push)];
    team.bid_manager.app().deliver_due(&routes, &addresses(&team.authority), plus(SLOTS[0], MINUTE)).unwrap();
    assert!(
        email.sent().is_empty() && push.sent().is_empty(),
        "the named PC still waits at the scheduled time: {:?} {:?}",
        email.sent(),
        push.sent()
    );

    team.hse_lead.app().deliver_due(&routes, &addresses(&team.authority), plus(SLOTS[0], 15 * MINUTE)).unwrap();
    assert!(
        email.sent().is_empty() && push.sent().is_empty(),
        "a PC the Authority did not name must not send: {:?} {:?}",
        email.sent(),
        push.sent()
    );

    team.bid_manager.app().deliver_due(&routes, &addresses(&team.authority), plus(SLOTS[0], 15 * MINUTE)).unwrap();
    let payload =
        ExternalPayload { tender_title: "Gas Pipeline EPC, Lot 2".into(), deadline: deadline(), days_remaining: 14 };
    assert_eq!(email.sent(), [(EMAIL.to_owned(), payload.clone())]);
    assert_eq!(push.sent(), [(PUSH.to_owned(), payload)]);
    let _ = workpack_id;
}

#[test]
fn standby_the_named_pc_does_not_send_after_15_minutes_when_the_authority_already_tried() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.sync_all();
    name_bid_manager_standby(&team);

    let authority_email = FakeRoute::new(Route::Email, Channel::Email);
    let authority_push = FakeRoute::new(Route::Push, Channel::Push);
    let authority_routes: Vec<(Route, &dyn NotificationRoute)> =
        vec![(Route::Email, &authority_email), (Route::Push, &authority_push)];
    team.authority.app().deliver_due(&authority_routes, &addresses(&team.authority), plus(SLOTS[0], MINUTE)).unwrap();
    assert!(!authority_email.sent().is_empty(), "the Authority PC sends the due email on time");

    let published = std::fs::read_to_string(
        team.workpack_dir.join(format!("reminder-attempts-{}.json", team.authority.app().device_id())),
    )
    .unwrap();
    for secret in [EMAIL, PUSH, "Gas Pipeline EPC", "Action needed in KotevIQ"] {
        assert!(!published.contains(secret), "the published attempt record holds {secret}: {published}");
    }

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email), (Route::Push, &push)];
    team.bid_manager.app().deliver_due(&routes, &addresses(&team.authority), plus(SLOTS[0], 15 * MINUTE)).unwrap();
    assert!(
        email.sent().is_empty() && push.sent().is_empty(),
        "the named PC must not send after the Authority already tried: {:?} {:?}",
        email.sent(),
        push.sent()
    );
    let _ = workpack_id;
}

#[test]
fn standby_a_failed_authority_attempt_stops_the_named_pc() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.sync_all();
    name_bid_manager_standby(&team);

    let refused = PortError::new(PortErrorKind::Denied, "mailbox refused");
    let authority_email = FakeRoute::scripted(Route::Email, Channel::Email, [Answer::Fail(refused)]);
    let authority_push = FakeRoute::new(Route::Push, Channel::Push);
    let authority_routes: Vec<(Route, &dyn NotificationRoute)> =
        vec![(Route::Email, &authority_email), (Route::Push, &authority_push)];
    team.authority.app().deliver_due(&authority_routes, &addresses(&team.authority), plus(SLOTS[0], MINUTE)).unwrap();

    let email = FakeRoute::new(Route::Email, Channel::Email);
    let push = FakeRoute::new(Route::Push, Channel::Push);
    let routes: Vec<(Route, &dyn NotificationRoute)> = vec![(Route::Email, &email), (Route::Push, &push)];
    team.bid_manager.app().deliver_due(&routes, &addresses(&team.authority), plus(SLOTS[0], 15 * MINUTE)).unwrap();
    assert!(
        email.sent().is_empty() && push.sent().is_empty(),
        "a failed Authority attempt still stops the named PC: {:?} {:?}",
        email.sent(),
        push.sent()
    );
    let _ = workpack_id;
}

fn production_pass(pc: &Pc, now: UtcMillis) -> Vec<Delivery> {
    let routes = pc.app().configured_notification_routes();
    let route_refs: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
    pc.app().deliver_due(&route_refs, &Addresses::new(), now).unwrap()
}

#[test]
fn sms_order_defaults_round_trips_and_rejects_invalid_order() {
    let team = Team::enrolled();
    let initial = team.authority.app().notification_routes_view().unwrap();
    assert_eq!(initial.sms_order, ["sms_android", "sms_modem", "sms_aggregator"]);

    let wanted = vec!["sms_modem".to_owned(), "sms_android".to_owned(), "sms_aggregator".to_owned()];
    let saved = team
        .authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            sms_order: Some(wanted.clone()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    assert_eq!(saved.sms_order, wanted);
    assert_eq!(team.authority.app().notification_routes_view().unwrap().sms_order, wanted);

    let kept = team.authority.app().save_notification_routes_view(&NotificationRoutesInput::default()).unwrap();
    assert_eq!(kept.sms_order, wanted, "sms_order: None must preserve the saved order");

    let zero_port = team
        .authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            smtp_port: Some(0),
            ..NotificationRoutesInput::default()
        })
        .unwrap_err();
    assert_eq!(zero_port.code, ErrorCode::Invalid);

    for bad in [
        vec!["sms_modem".to_owned(), "sms_modem".to_owned(), "sms_aggregator".to_owned()],
        vec!["sms_android".to_owned(), "sms_modem".to_owned()],
        vec!["email".to_owned(), "sms_modem".to_owned(), "sms_aggregator".to_owned()],
    ] {
        let refused = team
            .authority
            .app()
            .save_notification_routes_view(&NotificationRoutesInput {
                sms_order: Some(bad),
                ..NotificationRoutesInput::default()
            })
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Invalid);
    }
}

#[cfg(unix)]
#[test]
fn sms_order_the_authority_sets_modem_before_android_gateway() {
    let team = Team::enrolled();
    let _workpack_id = open_tender(&team);
    let received = team.authority.data_dir.join("modem-priority.txt");
    let (port, _modem) = pty_modem(&received);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let android_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits_copy = android_hits.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_copy = stop.clone();
    let server = thread::spawn(move || {
        while !stop_copy.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        continue;
                    }
                    if line.starts_with("POST ") {
                        hits_copy.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    let mut stream = stream;
                    let reply = r#"{"id":"smsA1"}"#;
                    let _ = write!(
                        stream,
                        "HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    team.authority
        .app()
        .save_notification_settings_view(None, None, Some("+2348012345678"), "Africa/Lagos", false)
        .unwrap();
    team.authority.app().set_sms_enabled_view(true).unwrap();
    let saved = team
        .authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            sms_url: Some(base),
            sms_user: Some("sms".to_owned()),
            sms_pass: Some("sms-pass".to_owned()),
            modem_port: Some(port),
            sms_order: Some(vec!["sms_modem".to_owned(), "sms_android".to_owned(), "sms_aggregator".to_owned()]),
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    assert_eq!(saved.sms_order, ["sms_modem", "sms_android", "sms_aggregator"]);

    let sms_routes: Vec<Route> = team
        .authority
        .app()
        .configured_notification_routes()
        .into_iter()
        .map(|(route, _)| route)
        .filter(|route| matches!(route, Route::SmsAndroid | Route::SmsModem | Route::SmsAggregator))
        .collect();
    assert_eq!(sms_routes, [Route::SmsModem, Route::SmsAndroid]);

    team.authority.app().deliver_due(&[], &Addresses::new(), ts(CONFIRMED_AT)).unwrap();
    let routes = team.authority.app().configured_notification_routes();
    let route_refs: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
    let sent = team.authority.app().deliver_due(&route_refs, &Addresses::new(), plus(SLOTS[2], MINUTE)).unwrap();
    let sms = sent.iter().find(|delivery| delivery.channel == Channel::Sms).expect("D-3 SMS");
    assert!(sms.outcome.is_ok(), "the due SMS must leave through the first route: {sms:#?}");
    let logged = team.authority.app().reminder_log(sms.notification_id).unwrap();
    assert_eq!(logged[0].route.as_deref(), Some("sms_modem"));
    let body = std::fs::read_to_string(&received).unwrap();
    assert!(body.contains("Action needed in KotevIQ"), "{body}");
    assert_eq!(android_hits.load(std::sync::atomic::Ordering::Relaxed), 0);

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = server.join();
}

#[cfg(unix)]
fn pty_modem_with_csq(received: &std::path::Path, csq_line: &str) -> (String, ChildGuard) {
    let script = r#"
import os, pty, select, sys, termios
out_path = sys.argv[1]
csq = sys.argv[2]
master, slave = pty.openpty()
attrs = termios.tcgetattr(slave)
attrs[3] = attrs[3] & ~termios.ECHO
termios.tcsetattr(slave, termios.TCSANOW, attrs)
print(os.ttyname(slave), flush=True)
buf = b""
text = b""
awaiting = False
while True:
    ready, _, _ = select.select([master], [], [], 20)
    if not ready:
        break
    chunk = os.read(master, 256)
    if not chunk:
        break
    if awaiting:
        text += chunk
        if b"\x1a" in text:
            open(out_path, "wb").write(text.split(b"\x1a", 1)[0])
            os.write(master, b"\r\n+CMGS: 42\r\n\r\nOK\r\n")
            awaiting = False
            text = b""
        continue
    buf += chunk
    while b"\r" in buf:
        raw, buf = buf.split(b"\r", 1)
        cmd = raw.decode()
        if cmd in ("ATE0", "AT+CMGF=1", 'AT+CSCS="IRA"'):
            os.write(master, b"\r\nOK\r\n")
        elif cmd.startswith('AT+CMGS="+') and cmd.endswith('"'):
            os.write(master, b"\r\n> ")
            awaiting = True
        elif cmd == "AT+CSQ":
            os.write(master, f"\r\n+CSQ: {csq}\r\n\r\nOK\r\n".encode())
        elif cmd:
            os.write(master, b"\r\nERROR\r\n")
"#;
    let mut child = std::process::Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(received)
        .arg(csq_line)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
    (line.trim().to_owned(), ChildGuard(child))
}

type RecordedRequests = Arc<Mutex<Vec<(String, Vec<String>)>>>;

fn health_standin(
    status_line: &'static str,
) -> (String, RecordedRequests, Arc<std::sync::atomic::AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let recorded = calls.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_copy = stop.clone();
    let server = thread::spawn(move || {
        while !stop_copy.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        continue;
                    }
                    let mut headers = Vec::new();
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap_or(0) == 0 {
                            break;
                        }
                        let header = header.trim_end();
                        if header.is_empty() {
                            break;
                        }
                        headers.push(header.to_owned());
                    }
                    recorded.lock().unwrap().push((line, headers));
                    let mut stream = stream;
                    let _ = write!(stream, "HTTP/1.1 {status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (base, calls, stop, server)
}

#[cfg(unix)]
#[test]
fn sms_health_daily_check_runs_once_per_day_for_gateway_and_modem() {
    let team = Team::enrolled();
    let (base, calls, stop, server) = health_standin("200 OK");
    let received = team.authority.data_dir.join("modem-health.txt");
    let (port, _modem) = pty_modem_with_csq(&received, "18,99");
    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            sms_url: Some(base.clone()),
            sms_user: Some("sms".to_owned()),
            sms_pass: Some("sms-secret".to_owned()),
            modem_port: Some(port.clone()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();

    let t0 = ts(CONFIRMED_AT);
    let routes = team.authority.app().configured_notification_routes();
    let route_refs: Vec<(Route, &dyn NotificationRoute)> =
        routes.iter().map(|(route, sender)| (*route, sender.as_ref())).collect();
    team.authority.app().deliver_due(&route_refs, &Addresses::new(), t0).unwrap();
    let health = team.authority.app().notification_routes_view().unwrap().sms_health;
    assert_eq!(health.checked_at, Some(t0));
    assert_eq!(health.android_gateway, RouteHealthStatus::Ok);
    assert_eq!(health.modem, RouteHealthStatus::Ok);
    assert_eq!(health.modem_signal, Some(18));
    {
        let seen = calls.lock().unwrap();
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert!(seen[0].0.starts_with("GET /health "), "{seen:?}");
        assert!(seen[0].1.iter().any(|h| h.to_ascii_lowercase().starts_with("authorization: basic ")), "{seen:?}");
    }

    team.authority.app().deliver_due(&route_refs, &Addresses::new(), plus(CONFIRMED_AT, 60 * MINUTE)).unwrap();
    assert_eq!(calls.lock().unwrap().len(), 1, "daily check must wait 24 hours before running again");

    let t1 = UtcMillis::new(t0.get() + SMS_HEALTH_CHECK_INTERVAL_MS).unwrap();
    team.authority.app().deliver_due(&route_refs, &Addresses::new(), t1).unwrap();
    assert_eq!(calls.lock().unwrap().len(), 2, "daily check must run again after 24 hours");
    assert_eq!(team.authority.app().notification_routes_view().unwrap().sms_health.checked_at, Some(t1));

    let rolled_back = UtcMillis::new(t1.get() - SMS_HEALTH_CHECK_INTERVAL_MS - MINUTE).unwrap();
    team.authority.app().deliver_due(&route_refs, &Addresses::new(), rolled_back).unwrap();
    assert_eq!(calls.lock().unwrap().len(), 3, "a backward clock step past 24 hours must re-run the check");
    assert_eq!(team.authority.app().notification_routes_view().unwrap().sms_health.checked_at, Some(rolled_back));

    let saved = std::fs::read_to_string(team.authority.data_dir.join("sms-health.json")).unwrap();
    for secret in ["sms-secret", base.as_str(), port.as_str(), "+234"] {
        assert!(!saved.contains(secret), "sms-health.json leaked {secret}: {saved}");
    }

    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            sms_url: Some(base),
            sms_user: Some("sms".to_owned()),
            modem_port: None,
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    let cleared = team.authority.app().notification_routes_view().unwrap().sms_health;
    assert_eq!(cleared.checked_at, None, "changing modem_port must clear stale health state");
    assert_eq!(cleared.modem, RouteHealthStatus::Unconfigured);

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = server.join();
}

#[test]
fn sms_health_check_reports_failures_and_refuses_non_authority() {
    let team = Team::enrolled();
    let refused = team.hse_lead.app().check_sms_health_view().unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotAllowed);

    let (base, _calls, stop, server) = health_standin("503 Service Unavailable");
    #[cfg(unix)]
    let (port, _modem) = {
        let received = team.authority.data_dir.join("modem-nosig.txt");
        pty_modem_with_csq(&received, "99,99")
    };
    #[cfg(not(unix))]
    let port = String::new();
    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            sms_url: Some(base),
            sms_user: Some("sms".to_owned()),
            sms_pass: Some("sms-secret".to_owned()),
            modem_port: (!port.is_empty()).then_some(port),
            ..NotificationRoutesInput::default()
        })
        .unwrap();

    let health = team.authority.app().check_sms_health_view().unwrap();
    assert!(health.checked_at.is_some());
    assert_eq!(health.android_gateway, RouteHealthStatus::Failed);
    #[cfg(unix)]
    {
        assert_eq!(health.modem, RouteHealthStatus::Failed);
        assert_eq!(health.modem_signal, None);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = server.join();
}

#[test]
fn standby_the_named_pc_sends_a_due_push_on_the_production_pass_after_15_minutes() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.authority.app().save_notification_settings_view(None, Some(PUSH), None, "Africa/Lagos", false).unwrap();
    let (base, calls, _server) = ntfy_standin();
    team.authority
        .app()
        .save_notification_routes_view(&NotificationRoutesInput {
            ntfy_url: Some(base),
            ntfy_token: Some("token".to_owned()),
            ..NotificationRoutesInput::default()
        })
        .unwrap();
    team.sync_all();
    name_bid_manager_standby(&team);

    let early = production_pass(&team.bid_manager, plus(SLOTS[0], MINUTE));
    assert!(
        early.iter().all(|delivery| delivery.channel != Channel::Push || delivery.outcome.is_err()),
        "the named PC still waits at the scheduled time: {early:?}"
    );
    assert!(
        calls
            .lock()
            .unwrap()
            .iter()
            .all(|call| call.method != "POST" || header_value(&call.headers, "x-delay").is_some()),
        "the named PC must not publish a due push at the scheduled time: {:?}",
        calls.lock().unwrap()
    );

    let sent = production_pass(&team.bid_manager, plus(SLOTS[0], 15 * MINUTE));
    let push = sent.iter().find(|delivery| delivery.channel == Channel::Push);
    assert!(
        push.is_some_and(|delivery| delivery.outcome.is_ok()),
        "the named PC must send the due push on the production pass: {sent:?}"
    );
    let recorded = calls.lock().unwrap();
    let due: Vec<_> = recorded
        .iter()
        .filter(|call| {
            call.method == "POST" && call.path == format!("/{PUSH}") && header_value(&call.headers, "x-delay").is_none()
        })
        .collect();
    assert_eq!(due.len(), 1, "the named PC must publish the due push once: {recorded:?}");
    assert_eq!(header_value(&due[0].headers, "authorization"), Some("Bearer token"));
    let shared = std::fs::read_to_string(team.workpack_dir.join("standby-delivery.json")).unwrap_or_default();
    for secret in [PUSH, "token", "Gas Pipeline EPC"] {
        assert!(!shared.contains(secret), "the shared standby delivery file holds {secret}: {shared}");
    }
    let _ = workpack_id;
}
