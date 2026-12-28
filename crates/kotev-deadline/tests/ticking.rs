//! The reminder engine as a scheduler drives it: one tick at a time, against a table kept the
//! way the store keeps it. A missed reminder is the worst outcome; a duplicate is acceptable.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{Table, authority_in, confirmed};
use kotev_deadline::delivery::{Attempt, DEFAULT_SMS_ROUTES, Route, after_failure, next_route};
use kotev_deadline::plan::{Audience, NotificationRow, Recipient, plan};
use kotev_domain::event::{CriticalFlagSet, DeadlineChanged, EventBody};
use kotev_domain::ids::{DeadlineChangeId, KeyId, NotificationId};
use kotev_domain::notification::{CLAIM_LEASE_MS, DeliveryStep, NotificationStatus};
use kotev_domain::state::TenderState;
use kotev_domain::tender::Channel;
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, ts, tz};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

const LAGOS: &str = "Africa/Lagos";
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn plus(at: UtcMillis, ms: i64) -> UtcMillis {
    UtcMillis::new(at.get() + ms).unwrap()
}

fn move_deadline(world: &mut World, at: UtcMillis, when: UtcMillis) {
    let change_id: DeadlineChangeId = world.fresh();
    world.now = when;
    let deadline = Deadline { at, tz: tz(LAGOS) };
    world.write(
        world.authority,
        EventBody::DeadlineChanged(DeadlineChanged { change_id, deadline, source_doc_id: None }),
    );
}

/// Ticks every `every` from `from` until before `until`, recording each send as sent.
fn run(
    table: &mut Table,
    state: &TenderState,
    audience: &Audience,
    (from, until, every): (UtcMillis, UtcMillis, i64),
) -> Vec<(NotificationRow, UtcMillis, bool)> {
    let mut sent = vec![];
    let mut now = from;
    while now < until {
        for due in table.tick(state, audience, true, now) {
            sent.push((table.row(due.notification_id), now, due.late));
            table.set_status(due.notification_id, NotificationStatus::Sent);
        }
        now = plus(now, every);
    }
    sent
}

/// The Lagos tender with SMS on and its rows planned on 10 January, D-14 to D-1 sent on time.
fn reminded_up_to_d1(d1: NotificationStatus) -> (World, Audience, Table) {
    let world = confirmed(World::deadline());
    let audience = authority_in(&world, LAGOS);
    let state = world.state();
    let mut table = Table::default();
    table.tick(&state, &audience, true, world.now);
    for at in ["2027-02-24T15:00:00Z", "2027-03-03T15:00:00Z", "2027-03-07T15:00:00Z", "2027-03-09T15:00:00Z"] {
        for due in table.tick(&state, &audience, true, ts(at)) {
            let done = if at == "2027-03-09T15:00:00Z" { d1 } else { NotificationStatus::Sent };
            table.set_status(due.notification_id, done);
        }
    }
    (world, audience, table)
}

#[test]
fn e_10_a_deadline_pulled_in_to_later_today_still_gets_a_reminder_on_every_channel() {
    // D-1 went out at 16:00 WAT on 9 March, or failed on every route. At 16:30 WAT the Authority
    // moves the deadline to 23:00 WAT that night. Every slot of the new deadline has passed, so
    // its newest one goes out at once, late, on every channel.
    for d1 in [NotificationStatus::Sent, NotificationStatus::Escalated] {
        let (mut world, audience, mut table) = reminded_up_to_d1(d1);
        let moved_at = ts("2027-03-09T15:30:00Z");
        let new_deadline = ts("2027-03-09T22:00:00Z");
        move_deadline(&mut world, new_deadline, moved_at);
        let sent = run(&mut table, &world.state(), &audience, (moved_at, new_deadline, MINUTE));
        let channels: BTreeSet<_> = sent.iter().map(|(row, _, late)| (row.slot.channel, *late)).collect();
        assert_eq!(
            channels,
            [(Channel::Email, true), (Channel::Push, true), (Channel::Sms, true)].into(),
            "old D-1 {d1:?}: {sent:?}"
        );
        assert!(sent.iter().all(|(_, at, _)| *at == moved_at), "sent at once: {sent:?}");
    }
}

#[test]
fn e_02_ticks_with_nothing_new_to_do_leave_the_table_as_it_is() {
    // Five more ticks with nothing new to do add no row and send nothing: after the move above,
    // and after a PC that was off from January until after the deadline, with no move at all.
    let (mut world, audience, mut table) = reminded_up_to_d1(NotificationStatus::Sent);
    let moved_at = ts("2027-03-09T15:30:00Z");
    move_deadline(&mut world, ts("2027-03-09T22:00:00Z"), moved_at);
    let state = world.state();
    run(&mut table, &state, &audience, (moved_at, plus(moved_at, 1), MINUTE));
    let rows = table.rows.len();
    for _ in 0..5 {
        assert_eq!(table.tick(&state, &audience, true, moved_at).len(), 0, "nothing more to send");
    }
    assert_eq!(table.rows.len(), rows, "{:#?}", table.rows);

    let world = confirmed(World::deadline());
    let audience = authority_in(&world, LAGOS);
    let state = world.state();
    let mut table = Table::default();
    table.tick(&state, &audience, true, world.now);
    let back = ts("2027-03-11T09:00:00Z");
    table.tick(&state, &audience, true, back);
    let rows = table.rows.len();
    for minute in 1..=5 {
        assert_eq!(table.tick(&state, &audience, true, plus(back, minute * MINUTE)).len(), 0, "nothing to send");
    }
    assert_eq!(table.rows.len(), rows, "{:#?}", table.rows);
}

/// The first minute tick from `from` that sends `row`, if any before `until`. Other sends are
/// recorded as sent.
fn first_send(
    table: &mut Table,
    state: &TenderState,
    audience: &Audience,
    row: NotificationId,
    (from, until): (UtcMillis, UtcMillis),
) -> Option<UtcMillis> {
    let mut now = from;
    while now < until {
        let sent = run(table, state, audience, (now, plus(now, 1), MINUTE));
        if sent.iter().any(|(r, _, _)| r.notification_id == row) {
            return Some(now);
        }
        now = plus(now, MINUTE);
    }
    None
}

fn fail(table: &mut Table, row: NotificationId, channel: Channel, at: UtcMillis) {
    let route = if channel == Channel::Email { Route::Email } else { Route::Push };
    let log = [Attempt { device_id: id(101), route, at }];
    let failed = after_failure(NotificationStatus::Sending { claimed_at: at }, channel, &[route], &log).unwrap();
    table.set_status(row, failed.status);
}

#[test]
fn e_10_a_retry_time_written_by_a_fast_clock_waits_no_longer_than_the_retry_interval() {
    // True time is D-3 and the PC clock is twelve hours fast. The D-3 email fails and stores a
    // retry time twelve hours ahead. A minute later the clock is put right: the retry goes out
    // within the fifteen-minute email interval, not twelve hours later.
    let world = confirmed(World::deadline());
    let audience = authority_in(&world, LAGOS);
    let state = world.state();
    let mut table = Table::default();
    table.tick(&state, &audience, true, world.now);
    let d3 = ts("2027-03-07T15:00:00Z");
    let fast = plus(d3, 12 * HOUR);
    let sends = table.tick(&state, &audience, true, fast);
    let email = sends.iter().map(|d| table.row(d.notification_id)).find(|r| r.slot.channel == Channel::Email).unwrap();
    assert_eq!(email.slot.scheduled_at, d3);
    fail(&mut table, email.notification_id, Channel::Email, fast);

    let fixed = plus(d3, MINUTE);
    let retried = first_send(&mut table, &state, &audience, email.notification_id, (fixed, plus(d3, DAY)));
    assert!(retried.is_some_and(|at| at <= plus(fixed, 15 * MINUTE)), "retried at {retried:?}");
}

#[test]
fn e_10_a_retry_dated_far_ahead_still_goes_out_before_the_deadline() {
    // The 07:00 WAT email on submission day holds a retry time of 1 June 2027.
    let world = confirmed(World::deadline());
    let audience = authority_in(&world, LAGOS);
    let state = world.state();
    let mut table = Table::default();
    table.tick(&state, &audience, true, world.now);
    let morning = ts("2027-03-10T06:00:00Z");
    let email =
        *table.rows.iter().find(|r| r.slot.scheduled_at == morning && r.slot.channel == Channel::Email).unwrap();
    table.set_status(email.notification_id, NotificationStatus::Failed { retry_at: ts("2027-06-01T00:00:00Z") });
    let deadline = World::deadline().at;
    let sent = first_send(&mut table, &state, &audience, email.notification_id, (morning, deadline));
    assert!(sent.is_some(), "{:?}", table.row(email.notification_id));
}

#[test]
fn e_10_a_retry_that_cannot_run_before_the_deadline_is_escalated_not_expired() {
    // The PC slept through 07:00 WAT and woke at 15:50 WAT. The late 07:00 email fails, and its
    // retry falls at 16:05 WAT, after the 16:00 WAT deadline. The Authority Desk must show it now.
    let world = confirmed(World::deadline());
    let audience = authority_in(&world, LAGOS);
    let state = world.state();
    let mut table = Table::default();
    table.tick(&state, &audience, true, world.now);
    let woke = ts("2027-03-10T14:50:00Z");
    let sends = table.tick(&state, &audience, true, woke);
    let email = sends.iter().map(|d| table.row(d.notification_id)).find(|r| r.slot.channel == Channel::Email).unwrap();
    fail(&mut table, email.notification_id, Channel::Email, woke);

    table.tick(&state, &audience, true, plus(woke, MINUTE));
    assert_eq!(table.row(email.notification_id).status, NotificationStatus::Escalated);
    run(&mut table, &state, &audience, (plus(woke, 2 * MINUTE), plus(World::deadline().at, HOUR), MINUTE));
    assert_eq!(table.row(email.notification_id).status, NotificationStatus::Escalated);
}

fn authority_and_bid_manager(world: &World) -> Audience {
    Audience {
        authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
        bid_managers: vec![Recipient { key_id: world.bid_manager, tz: tz(LAGOS) }],
    }
}

#[test]
fn e_10_one_tick_with_a_clock_past_the_deadline_loses_no_reminder() {
    // On 20 February the PC clock reads 20 April for one tick, then is put right. Every reminder
    // from D-14 on still goes out at its time.
    let world = confirmed(World::deadline());
    let audience = authority_and_bid_manager(&world);
    let state = world.state();
    let mut table = Table::default();
    table.tick(&state, &audience, true, world.now);
    assert_eq!(table.rows.len(), 26);
    table.tick(&state, &audience, true, ts("2027-04-20T09:00:00Z"));

    let sent = run(&mut table, &state, &audience, (ts("2027-02-20T09:00:00Z"), World::deadline().at, HOUR));
    let sent: BTreeSet<_> = sent
        .iter()
        .map(|(row, _, late)| (row.slot.scheduled_at, row.slot.channel, row.slot.recipient, *late))
        .collect();
    let planned: BTreeSet<_> =
        plan(&state, &audience, true).iter().map(|s| (s.scheduled_at, s.channel, s.recipient, false)).collect();
    assert_eq!(sent, planned);
}

// ---- property: no owed reminder is lost -------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Outcome {
    Sent,
    Failed,
    /// The app is killed after it claims the row, before the message leaves.
    Crash,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// The PC ticks this many minutes after the last step, and its sends end this way.
    Tick { minutes: i64, outcome: Outcome },
    /// The PC sleeps, or the app is closed, for this many minutes.
    Sleep { minutes: i64 },
    /// The Authority moves the deadline to this many minutes from now.
    MoveTo { minutes: i64 },
    /// The Authority moves the deadline this many minutes earlier or later.
    MoveBy { minutes: i64 },
    /// The PC clock is set this many minutes away from true time. Zero puts it right.
    Clock { minutes: i64 },
}

fn outcome() -> impl Strategy<Value = Outcome> {
    prop_oneof![3 => Just(Outcome::Sent), 1 => Just(Outcome::Failed), 1 => Just(Outcome::Crash)]
}

/// A healthy app keeps running, but the network may still fail a send.
fn healthy_outcome() -> impl Strategy<Value = Outcome> {
    prop_oneof![3 => Just(Outcome::Sent), 1 => Just(Outcome::Failed)]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => (prop_oneof![1i64..=10, 1i64..=24 * 60, 1i64..=7 * 24 * 60], outcome())
            .prop_map(|(minutes, outcome)| Step::Tick { minutes, outcome }),
        1 => (1i64..=10 * 24 * 60).prop_map(|minutes| Step::Sleep { minutes }),
        1 => prop_oneof![1i64..=24 * 60, 1i64..=30 * 24 * 60].prop_map(|minutes| Step::MoveTo { minutes }),
        1 => prop_oneof![-12 * 60i64..=12 * 60, -14 * 24 * 60i64..=14 * 24 * 60]
            .prop_map(|minutes| Step::MoveBy { minutes }),
        1 => prop_oneof![Just(0i64), -2 * 24 * 60i64..=60 * 24 * 60].prop_map(|minutes| Step::Clock { minutes }),
    ]
}

fn routes(channel: Channel) -> &'static [Route] {
    match channel {
        Channel::Sms => &DEFAULT_SMS_ROUTES,
        Channel::Email => &[Route::Email],
        _ => &[Route::Push],
    }
}

/// One tender, its notification table and the PC that sends its reminders.
struct Sim {
    world: World,
    state: TenderState,
    audience: Audience,
    sms: bool,
    table: Table,
    attempts: BTreeMap<NotificationId, Vec<Attempt>>,
    /// The true time each row was sent.
    sent: BTreeMap<NotificationId, UtcMillis>,
    now: UtcMillis,
    /// The PC clock minus true time.
    offset: i64,
}

impl Sim {
    fn new(deadline_in: i64, sms: bool, critical: bool) -> Self {
        let start = World::new().now;
        let mut world = confirmed(Deadline { at: plus(start, deadline_in * MINUTE), tz: tz(LAGOS) });
        if critical {
            world.write(world.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
        }
        let audience = Audience {
            authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
            bid_managers: vec![Recipient { key_id: world.bid_manager, tz: tz("Asia/Dubai") }],
        };
        let state = world.state();
        let mut sim = Self {
            world,
            state,
            audience,
            sms,
            table: Table::default(),
            attempts: BTreeMap::new(),
            sent: BTreeMap::new(),
            now: start,
            offset: 0,
        };
        sim.tick(Outcome::Sent);
        sim
    }

    fn deadline(&self) -> UtcMillis {
        self.state.tender.as_ref().unwrap().confirmed.as_ref().unwrap().deadline.at
    }

    fn tick(&mut self, outcome: Outcome) {
        let pc = plus(self.now, self.offset);
        for due in self.table.tick(&self.state, &self.audience, self.sms, pc) {
            let row = self.table.row(due.notification_id);
            let claimed = row.status.as_of(pc).after(DeliveryStep::Claim { at: pc }).expect("a due row can be claimed");
            self.table.set_status(row.notification_id, claimed);
            match outcome {
                Outcome::Sent => {
                    self.table.set_status(row.notification_id, NotificationStatus::Sent);
                    self.sent.insert(row.notification_id, self.now);
                }
                Outcome::Failed => {
                    let routes = routes(row.slot.channel);
                    let log = self.attempts.entry(row.notification_id).or_default();
                    let route = next_route(row.slot.channel, routes, log).expect("an open row has a route left");
                    log.push(Attempt { device_id: id(101), route, at: pc });
                    let after = after_failure(claimed, row.slot.channel, routes, log).unwrap();
                    self.table.set_status(row.notification_id, after.status);
                }
                Outcome::Crash => return,
            }
        }
    }

    fn move_deadline(&mut self, to: UtcMillis) {
        if to == self.deadline() {
            return;
        }
        move_deadline(&mut self.world, to, self.now);
        self.state = self.world.state();
        // Handler E-02: the PC acts on the new deadline at once.
        self.tick(Outcome::Sent);
    }

    fn apply(&mut self, step: Step) {
        match step {
            Step::Tick { minutes, outcome } => {
                self.now = plus(self.now, minutes * MINUTE);
                self.tick(outcome);
            }
            Step::Sleep { minutes } => self.now = plus(self.now, minutes * MINUTE),
            Step::MoveTo { minutes } => self.move_deadline(plus(self.now, minutes * MINUTE)),
            Step::MoveBy { minutes } => {
                let to = plus(self.deadline(), minutes * MINUTE).max(plus(self.now, MINUTE));
                self.move_deadline(to);
            }
            Step::Clock { minutes } => self.offset = minutes * MINUTE,
        }
    }

    /// When a healthy scheduler wakes next: the earliest time a row's way out opens, the
    /// deadline, or a day from now. The real one also ticks every minute, which matters here only
    /// for an SMS held by quiet hours. Quiet hours end a day before the deadline, so a daily tick
    /// still sends it in time, and a tick costs two milliseconds in a test build.
    fn next_wake(&self) -> UtcMillis {
        let lease = CLAIM_LEASE_MS;
        self.table
            .rows
            .iter()
            .filter_map(|r| match r.status {
                NotificationStatus::Scheduled => Some(r.slot.scheduled_at),
                NotificationStatus::Failed { retry_at } => Some(retry_at),
                NotificationStatus::Sending { claimed_at } => Some(plus(claimed_at, lease)),
                _ => None,
            })
            .chain([self.deadline()])
            .filter(|at| *at > self.now)
            .fold(plus(self.now, DAY), UtcMillis::min)
    }
}

fn group(row: &NotificationRow) -> (Channel, KeyId) {
    (row.slot.channel, row.slot.recipient)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: RngSeed::Fixed(20_261_127),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// After any sequence of deadline moves, ticks, failed and crashed sends, clock jumps and
    /// sleep, an app that keeps running and ticking with a correct clock until the deadline gets
    /// every owed reminder out, on every channel to every recipient, or escalates it to the
    /// Authority Desk. Ticks with nothing new to do then add nothing to the table.
    #[test]
    fn e_10_no_owed_reminder_is_lost_and_the_table_settles(
        deadline_in in prop_oneof![10i64..=24 * 60, 10i64..=30 * 24 * 60],
        sms in any::<bool>(),
        critical in any::<bool>(),
        steps in prop::collection::vec(step(), 0..16),
        healthy in prop::collection::vec(healthy_outcome(), 1..4),
    ) {
        let mut sim = Sim::new(deadline_in, sms, critical);
        for step in &steps {
            sim.apply(*step);
        }

        sim.offset = 0;
        let deadline = sim.deadline();
        let owed = sim.now < deadline;
        let end = plus(deadline, CLAIM_LEASE_MS + MINUTE);
        for outcome in healthy.iter().cycle() {
            if sim.now > end {
                break;
            }
            sim.tick(*outcome);
            sim.now = sim.next_wake();
        }

        if owed {
            let planned = plan(&sim.state, &sim.audience, sim.sms);
            let current: Vec<&NotificationRow> = sim.table.rows.iter().filter(|r| planned.contains(&r.slot)).collect();
            for slot in &planned {
                let key = (slot.channel, slot.recipient);
                let reached = current.iter().any(|r| {
                    group(r) == key
                        && (sim.sent.get(&r.notification_id).is_some_and(|at| *at < deadline)
                            || r.status == NotificationStatus::Escalated)
                });
                prop_assert!(reached, "{key:?} got nothing for the deadline {deadline:?}: {:#?}", sim.table.rows);
            }
        }

        let rows = sim.table.rows.len();
        for days in [1, 7, 30] {
            sim.now = plus(end, days * DAY);
            sim.tick(Outcome::Sent);
        }
        prop_assert_eq!(sim.table.rows.len(), rows, "ticks with nothing new to do grew the table");
    }
}
