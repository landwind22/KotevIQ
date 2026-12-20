//! Reminder layer 3, `--deliver-due`, on a real store with routes that record what they are
//! given. Each run ticks every Work Pack, stores the tick's decisions, claims each due row and
//! records the attempt.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Pc, Team, deadline, open_tender, tender};
use kotev_app::ports::{NotificationRoute, ObjectName, PortError, PortErrorKind, PortResult};
use kotev_deadline::delivery::Route;
use kotev_desktop::reminders::{Addresses, Delivery, NO_ROUTE, Routes, WindowTick};
use kotev_desktop::views::PassView;
use kotev_desktop::{App, CommandError, ErrorCode};
use kotev_domain::event::{DeadlineChanged, DeadlineConfirmed, DocumentAdded, EventBody, SectionSeed, TenderCreated};
use kotev_domain::ids::{EventId, WorkpackId};
use kotev_domain::notification::{CLAIM_LEASE_MS, ExternalPayload, NotificationStatus};
use kotev_domain::org::{Department, Role};
use kotev_domain::tender::{Channel, DocKind, PageNo, ReadabilityReport};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_store::LoggedAttempt;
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
    assert_eq!(email.sent(), [(EMAIL.to_owned(), payload)]);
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
    assert!(email.sent().is_empty() && push.sent().is_empty());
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
    let app = Arc::new(pc.app.take().unwrap());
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
    assert_eq!(email.sent(), [email_at_d7()]);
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
    assert_eq!(email.sent(), [email_at_d7()], "sent once");
    let rows = team.authority.app().reminders(workpack_id).unwrap();
    let sent = rows.iter().find(|r| r.status == NotificationStatus::Sent).unwrap();
    let logged = team.authority.app().reminder_log(sent.notification_id).unwrap();
    assert!(!logged[0].late, "sent on time");
}
