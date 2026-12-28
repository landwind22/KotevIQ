#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;

use common::{Table, authority_in, confirmed, times};
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use kotev_deadline::plan::{Audience, NewRow, Recipient, Reminder, Slot, deadline_reminder_times, dedupe_key, plan};
use kotev_deadline::quiet::sms_time;
use kotev_deadline::schedule::{Tick, tick};
use kotev_domain::event::{CriticalFlagSet, DeadlineChanged, EventBody, MilestoneSet};
use kotev_domain::ids::{DeadlineChangeId, MilestoneId, WorkpackId};
use kotev_domain::notification::NotificationStatus;
use kotev_domain::tender::{Channel, TenderStatus};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, text, ts, tz, workpack};
use proptest::prelude::*;

const LAGOS: &str = "Africa/Lagos";

fn lagos_world() -> World {
    confirmed(World::deadline())
}

fn move_deadline(world: &mut World, at: &str) {
    let change_id: DeadlineChangeId = world.fresh();
    let deadline = Deadline { at: ts(at), tz: tz(LAGOS) };
    world.write(
        world.authority,
        EventBody::DeadlineChanged(DeadlineChanged { change_id, deadline, source_doc_id: None }),
    );
}

fn set_milestone(world: &mut World, due_at: &str, channels: &[Channel]) -> MilestoneId {
    let milestone_id: MilestoneId = world.fresh();
    let body = EventBody::MilestoneSet(MilestoneSet {
        milestone_id,
        name: text("Draft ready"),
        due_at: ts(due_at),
        channels: channels.iter().copied().collect(),
    });
    world.write(world.authority, body);
    milestone_id
}

fn set_critical(world: &mut World) {
    world.write(world.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
}

fn milestone_times(slots: &BTreeSet<Slot>, milestone_id: MilestoneId, channel: Channel) -> Vec<UtcMillis> {
    slots
        .iter()
        .filter(|s| s.reminder == Reminder::Milestone(milestone_id) && s.channel == channel)
        .map(|s| s.scheduled_at)
        .collect()
}

// ---- N-01 times -------------------------------------------------------------------------

#[test]
fn fr_31_n01_fires_14_7_3_and_1_days_before_and_at_7_on_submission_day() {
    // 16:00 WAT on Wednesday 10 March 2027. Lagos has no daylight saving.
    let times = deadline_reminder_times(&World::deadline(), &tz(LAGOS));
    assert_eq!(
        times,
        [
            ts("2027-02-24T15:00:00Z"),
            ts("2027-03-03T15:00:00Z"),
            ts("2027-03-07T15:00:00Z"),
            ts("2027-03-09T15:00:00Z"),
            ts("2027-03-10T06:00:00Z"),
        ]
    );
}

#[test]
fn n01_keeps_the_local_time_across_a_spring_forward() {
    // London moves to BST at 01:00 UTC on Sunday 28 March 2027. The deadline is noon BST that day,
    // so the day before it is 23 hours long and D-1 falls 23 hours before the deadline.
    let deadline = Deadline { at: ts("2027-03-28T11:00:00Z"), tz: tz("Europe/London") };
    let times = deadline_reminder_times(&deadline, &tz("Europe/London"));
    assert_eq!(
        times,
        [
            ts("2027-03-14T12:00:00Z"),
            ts("2027-03-21T12:00:00Z"),
            ts("2027-03-25T12:00:00Z"),
            ts("2027-03-27T12:00:00Z"),
            ts("2027-03-28T06:00:00Z"),
        ]
    );
}

#[test]
fn n01_keeps_the_local_time_across_a_fall_back() {
    // London returns to GMT at 01:00 UTC on Sunday 31 October 2027. The deadline is noon GMT that
    // day, so D-1 falls 25 hours before the deadline and every earlier reminder is at 11:00 UTC.
    let deadline = Deadline { at: ts("2027-10-31T12:00:00Z"), tz: tz("Europe/London") };
    let times = deadline_reminder_times(&deadline, &tz("Europe/London"));
    assert_eq!(
        times,
        [
            ts("2027-10-17T11:00:00Z"),
            ts("2027-10-24T11:00:00Z"),
            ts("2027-10-28T11:00:00Z"),
            ts("2027-10-30T11:00:00Z"),
            ts("2027-10-31T07:00:00Z"),
        ]
    );
}

#[test]
fn n01_keeps_the_local_time_across_a_new_york_spring_forward() {
    // New York moves to EDT on Sunday 14 March 2027. The deadline is 17:00 EDT on Monday 15 March.
    let deadline = Deadline { at: ts("2027-03-15T21:00:00Z"), tz: tz("America/New_York") };
    let times = deadline_reminder_times(&deadline, &tz("America/New_York"));
    assert_eq!(
        times,
        [
            ts("2027-03-01T22:00:00Z"),
            ts("2027-03-08T22:00:00Z"),
            ts("2027-03-12T22:00:00Z"),
            ts("2027-03-14T21:00:00Z"),
            ts("2027-03-15T11:00:00Z"),
        ]
    );
}

#[test]
fn fr_31_the_morning_reminder_is_at_7_in_the_authority_zone() {
    // The tender closes at 16:00 in Lagos; the Authority works in Dubai, four hours ahead of UTC.
    let times = deadline_reminder_times(&World::deadline(), &tz("Asia/Dubai"));
    assert_eq!(times.last(), Some(&ts("2027-03-10T03:00:00Z")));
}

#[test]
fn fr_31_no_morning_reminder_when_the_deadline_is_before_7() {
    let deadline = Deadline { at: ts("2027-03-10T05:30:00Z"), tz: tz(LAGOS) };
    let times = deadline_reminder_times(&deadline, &tz(LAGOS));
    assert_eq!(times.len(), 4);
    assert!(times.iter().all(|t| *t < deadline.at));
}

// ---- plan -------------------------------------------------------------------------------

#[test]
fn uc_02_nothing_is_planned_before_the_authority_confirms_the_deadline() {
    let mut world = World::new();
    world.create_tender();
    assert!(plan(&world.state(), &authority_in(&world, LAGOS), true).is_empty());
}

#[test]
fn nothing_is_planned_once_the_tender_is_submitted() {
    let world = lagos_world();
    let mut state = world.state();
    for status in [TenderStatus::Submitted, TenderStatus::Closed, TenderStatus::Shredded] {
        state.tender.as_mut().unwrap().status = status;
        assert!(plan(&state, &authority_in(&world, LAGOS), true).is_empty(), "{status:?}");
    }
}

#[test]
fn fr_31_email_and_push_go_to_the_authority_at_every_n01_time() {
    let world = lagos_world();
    let slots = plan(&world.state(), &authority_in(&world, LAGOS), false);
    let expected = deadline_reminder_times(&World::deadline(), &tz(LAGOS));
    assert_eq!(times(&slots, Channel::Email), expected);
    assert_eq!(times(&slots, Channel::Push), expected);
    assert!(times(&slots, Channel::Sms).is_empty(), "SMS is off unless the organisation switches it on");
    assert!(slots.iter().all(|s| s.recipient == world.authority && s.reminder == Reminder::Deadline));
}

#[test]
fn n01_an_opted_in_bid_manager_gets_the_same_reminders() {
    let world = lagos_world();
    let audience = Audience {
        authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
        bid_managers: vec![Recipient { key_id: world.bid_manager, tz: tz(LAGOS) }],
    };
    let slots = plan(&world.state(), &audience, false);
    let for_bid_manager: Vec<_> =
        slots.iter().filter(|s| s.recipient == world.bid_manager).map(|s| (s.scheduled_at, s.channel)).collect();
    let for_authority: Vec<_> =
        slots.iter().filter(|s| s.recipient == world.authority).map(|s| (s.scheduled_at, s.channel)).collect();
    assert_eq!(for_bid_manager.len(), 10);
    assert_eq!(for_bid_manager, for_authority);
}

#[test]
fn fr_32_sms_joins_for_the_last_three_days_only() {
    let world = lagos_world();
    let slots = plan(&world.state(), &authority_in(&world, LAGOS), true);
    assert_eq!(
        times(&slots, Channel::Sms),
        [ts("2027-03-07T15:00:00Z"), ts("2027-03-09T15:00:00Z"), ts("2027-03-10T06:00:00Z")]
    );
}

#[test]
fn fr_90_a_critical_tender_gets_sms_for_every_reminder() {
    let mut world = lagos_world();
    set_critical(&mut world);
    let slots = plan(&world.state(), &authority_in(&world, LAGOS), true);
    assert_eq!(times(&slots, Channel::Sms), deadline_reminder_times(&World::deadline(), &tz(LAGOS)));

    let sms_off = plan(&world.state(), &authority_in(&world, LAGOS), false);
    assert!(times(&sms_off, Channel::Sms).is_empty(), "critical does not override the organisation switch");
}

#[test]
fn fr_32_the_sms_window_counts_calendar_days_across_a_fall_back() {
    // D-3 is 73 hours before this deadline, because the clocks go back in between. It still gets
    // an SMS: the window is the last three calendar days, not 72 elapsed hours.
    let deadline = Deadline { at: ts("2027-10-31T12:00:00Z"), tz: tz("Europe/London") };
    let world = confirmed(deadline);
    let slots = plan(&world.state(), &authority_in(&world, "Europe/London"), true);
    assert_eq!(
        times(&slots, Channel::Sms),
        [ts("2027-10-28T11:00:00Z"), ts("2027-10-30T11:00:00Z"), ts("2027-10-31T07:00:00Z")]
    );
}

#[test]
fn quiet_hours_move_a_critical_sms_to_7_and_leave_email_on_time() {
    // 23:00 WAT deadline. D-14 falls at 23:00, inside quiet hours: the SMS waits for 07:00.
    // D-1 falls exactly at the start of the final day, which is exempt.
    let mut world = confirmed(Deadline { at: ts("2027-03-10T22:00:00Z"), tz: tz(LAGOS) });
    set_critical(&mut world);
    let slots = plan(&world.state(), &authority_in(&world, LAGOS), true);
    let sms = times(&slots, Channel::Sms);
    assert_eq!(sms.first(), Some(&ts("2027-02-25T06:00:00Z")));
    assert!(sms.contains(&ts("2027-03-09T22:00:00Z")), "D-1 is in the final day: {sms:?}");
    assert_eq!(times(&slots, Channel::Email).first(), Some(&ts("2027-02-24T22:00:00Z")));
}

#[test]
fn n03_fires_a_day_before_a_milestone_and_at_its_due_time_on_its_channels() {
    let mut world = lagos_world();
    let milestone = set_milestone(&mut world, "2027-03-03T08:00:00Z", &[Channel::InApp, Channel::Email, Channel::Ics]);
    let slots = plan(&world.state(), &authority_in(&world, LAGOS), false);
    let expected = [ts("2027-03-02T08:00:00Z"), ts("2027-03-03T08:00:00Z")];
    assert_eq!(milestone_times(&slots, milestone, Channel::InApp), expected);
    assert_eq!(milestone_times(&slots, milestone, Channel::Email), expected);
    assert!(milestone_times(&slots, milestone, Channel::Ics).is_empty(), "the .ics file carries its own alarms");
    assert!(milestone_times(&slots, milestone, Channel::Push).is_empty(), "only the milestone's channels");
}

#[test]
fn n03_milestone_sms_needs_sms_switched_on_and_keeps_quiet_hours() {
    // Due at 22:30 WAT: both the day-before and the due-time SMS wait for 07:00.
    let mut world = lagos_world();
    let milestone = set_milestone(&mut world, "2027-03-03T21:30:00Z", &[Channel::Sms]);
    let off = plan(&world.state(), &authority_in(&world, LAGOS), false);
    assert_eq!(milestone_times(&off, milestone, Channel::Sms), Vec::<UtcMillis>::new());
    let on = plan(&world.state(), &authority_in(&world, LAGOS), true);
    assert_eq!(milestone_times(&on, milestone, Channel::Sms), [ts("2027-03-03T06:00:00Z"), ts("2027-03-04T06:00:00Z")]);
}

#[test]
fn n03_a_milestone_left_after_a_moved_deadline_is_not_reminded() {
    let mut world = lagos_world();
    let milestone = set_milestone(&mut world, "2027-03-05T08:00:00Z", &[Channel::Email]);
    move_deadline(&mut world, "2027-03-04T15:00:00Z");
    let slots = plan(&world.state(), &authority_in(&world, LAGOS), false);
    assert_eq!(milestone_times(&slots, milestone, Channel::Email), [ts("2027-03-04T08:00:00Z")]);
}

// ---- tick: moving the stored rows to the plan ---------------------------------------------

#[test]
fn dedupe_planning_twice_yields_the_same_rows() {
    let world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let first = plan(&world.state(), &audience, true);
    assert_eq!(plan(&world.state(), &audience, true), first);

    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, world.now);
    assert_eq!(table.rows.len(), first.len());
    let again = tick(&table.rows, &world.state(), &audience, true, world.now);
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn e_02_a_moved_deadline_cancels_every_pending_row_and_creates_the_new_ones() {
    let mut world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, world.now);

    // The D-14 reminders went out on 24 February. One later row failed and awaits a retry.
    let now = ts("2027-02-25T10:00:00Z");
    let sent: Vec<_> = table.rows.iter().filter(|r| r.slot.scheduled_at < now).map(|r| r.notification_id).collect();
    assert_eq!(sent.len(), 2);
    for id in &sent {
        table.set_status(*id, NotificationStatus::Sent);
    }
    let failed = table.rows.iter().find(|r| r.slot.scheduled_at > now).unwrap().notification_id;
    table.set_status(failed, NotificationStatus::Failed { retry_at: ts("2027-02-25T09:15:00Z") });

    move_deadline(&mut world, "2027-03-18T15:00:00Z");
    let change = tick(&table.rows, &world.state(), &audience, true, now);

    let pending: BTreeSet<_> = table
        .rows
        .iter()
        .filter(|r| matches!(r.status, NotificationStatus::Scheduled | NotificationStatus::Failed { .. }))
        .map(|r| r.notification_id)
        .collect();
    assert_eq!(change.cancel.iter().copied().collect::<BTreeSet<_>>(), pending);
    assert!(change.cancel.contains(&failed));
    assert!(sent.iter().all(|id| !change.cancel.contains(id)), "sent rows are never touched");

    let new_times: BTreeSet<_> = change.create.iter().map(|r| r.slot.scheduled_at).collect();
    let expected: BTreeSet<_> = [
        "2027-03-04T15:00:00Z",
        "2027-03-11T15:00:00Z",
        "2027-03-15T15:00:00Z",
        "2027-03-17T15:00:00Z",
        "2027-03-18T06:00:00Z",
    ]
    .into_iter()
    .map(ts)
    .collect();
    assert_eq!(new_times, expected);

    table.apply(&change, now);
    let again = tick(&table.rows, &world.state(), &audience, true, now);
    assert!(again.is_empty(), "E-02 is idempotent: {again:?}");
}

#[test]
fn e_02_a_slot_the_new_deadline_shares_with_the_old_one_is_planned_again_for_the_new_deadline() {
    // A move of exactly one week puts the new D-14 at the time of the old D-7. The old row, and its
    // copies staged outside the app, state the old deadline, so it is withdrawn and replaced.
    let mut world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, false, world.now);
    let old_d7: Vec<_> = table
        .rows
        .iter()
        .filter(|r| r.slot.scheduled_at == ts("2027-03-03T15:00:00Z"))
        .map(|r| r.notification_id)
        .collect();
    assert_eq!(old_d7.len(), 2);

    move_deadline(&mut world, "2027-03-17T15:00:00Z");
    let change = tick(&table.rows, &world.state(), &audience, false, world.now);
    assert_eq!(change.cancel.len(), 10);
    assert!(old_d7.iter().all(|id| change.cancel.contains(id)));
    let shared: Vec<_> = change.create.iter().filter(|r| r.slot.scheduled_at == ts("2027-03-03T15:00:00Z")).collect();
    assert_eq!(shared.len(), 2);
    assert!(shared.iter().all(|r| r.slot.deadline_at == ts("2027-03-17T15:00:00Z") && r.generation == 0));
}

#[test]
fn e_02_a_row_in_flight_or_finished_is_never_touched() {
    let mut world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, false, world.now);
    let untouchable = [
        NotificationStatus::Sending { claimed_at: world.now },
        NotificationStatus::Sent,
        NotificationStatus::Delivered,
        NotificationStatus::Escalated,
        NotificationStatus::Cancelled,
    ];
    let ids: Vec<_> = table.rows.iter().take(untouchable.len()).map(|r| r.notification_id).collect();
    for (id, status) in ids.iter().zip(untouchable) {
        table.set_status(*id, status);
    }

    move_deadline(&mut world, "2027-03-18T15:00:00Z");
    let change = tick(&table.rows, &world.state(), &audience, false, world.now);
    assert!(ids.iter().all(|id| !change.cancel.contains(id) && !change.escalate.contains(id)));
    assert_eq!(change.cancel.len(), table.rows.len() - untouchable.len());
}

#[test]
fn e_02_a_reminder_whose_time_passed_before_it_was_planned_is_not_created() {
    // Critical is switched on after D-7: the D-14 and D-7 SMS would only arrive as stale noise.
    let mut world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, world.now);
    set_critical(&mut world);
    let change = tick(&table.rows, &world.state(), &audience, true, ts("2027-03-04T09:00:00Z"));
    assert!(change.create.is_empty(), "{change:?}");
}

fn with_bid_manager(world: &World) -> Audience {
    Audience {
        authority: Recipient { key_id: world.authority, tz: tz(LAGOS) },
        bid_managers: vec![Recipient { key_id: world.bid_manager, tz: tz(LAGOS) }],
    }
}

/// The time, channel and recipient of each row a tick creates.
fn created(change: &Tick) -> BTreeSet<(UtcMillis, Channel, kotev_domain::ids::KeyId)> {
    change.create.iter().map(|r| (r.slot.scheduled_at, r.slot.channel, r.slot.recipient)).collect()
}

#[test]
fn e_02_a_deadline_confirmed_inside_its_last_reminder_window_still_gets_one_reminder_per_channel() {
    // Confirmed at 09:00 WAT for 16:00 WAT the same day: every N-01 slot has passed. The latest one,
    // 07:00 WAT, goes out at once and late; the older ones are not created.
    let world = confirmed(Deadline { at: ts("2027-03-10T15:00:00Z"), tz: tz(LAGOS) });
    let audience = with_bid_manager(&world);
    let now = ts("2027-03-10T08:00:00Z");
    let change = tick(&[], &world.state(), &audience, true, now);

    let morning = ts("2027-03-10T06:00:00Z");
    let expected: BTreeSet<_> = [world.authority, world.bid_manager]
        .into_iter()
        .flat_map(|key| [Channel::Email, Channel::Push, Channel::Sms].map(|channel| (morning, channel, key)))
        .collect();
    assert_eq!(created(&change), expected);

    let mut table = Table::default();
    table.apply(&change, now);
    let out = tick(&table.rows, &world.state(), &audience, true, now);
    assert_eq!(out.send.len(), 6, "{out:?}");
    assert!(out.send.iter().all(|d| d.late), "sent at once, marked late");
    assert!(out.create.is_empty() && out.cancel.is_empty(), "E-02 is idempotent: {out:?}");
}

#[test]
fn e_02_a_deadline_moved_to_today_sends_its_latest_reminder_at_once_marked_late() {
    // Six weeks out, then an addendum moves it to 16:00 WAT today, read at 08:00 WAT.
    let mut world = lagos_world();
    let audience = with_bid_manager(&world);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, ts("2027-02-01T09:00:00Z"));
    let old_rows = table.rows.len();

    move_deadline(&mut world, "2027-02-02T15:00:00Z");
    let now = ts("2027-02-02T07:00:00Z");
    let change = tick(&table.rows, &world.state(), &audience, true, now);
    assert_eq!(change.cancel.len(), old_rows, "every row of the old deadline is withdrawn");
    let morning = ts("2027-02-02T06:00:00Z");
    assert!(created(&change).iter().all(|(at, _, _)| *at == morning), "{:?}", created(&change));
    assert_eq!(change.create.len(), 6);

    table.apply(&change, now);
    let out = tick(&table.rows, &world.state(), &audience, true, now);
    assert_eq!(out.send.len(), 6, "{out:?}");
    assert!(out.send.iter().all(|d| d.late));
}

#[test]
fn e_02_no_catch_up_when_a_reminder_for_the_current_deadline_already_went_out() {
    // D-1 went out. The deadline then moved away and back after the 07:00 reminder's time: the
    // 07:00 rows were withdrawn, but the Authority was already reminded of this deadline.
    let mut world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, true, world.now);
    let d1: Vec<_> = table
        .rows
        .iter()
        .filter(|r| r.slot.scheduled_at == ts("2027-03-09T15:00:00Z"))
        .map(|r| r.notification_id)
        .collect();
    assert_eq!(d1.len(), 3);
    for id in d1 {
        table.set_status(id, NotificationStatus::Sent);
    }
    let now = ts("2027-03-10T08:00:00Z");
    move_deadline(&mut world, "2027-03-18T15:00:00Z");
    table.tick(&world.state(), &audience, true, now);
    move_deadline(&mut world, "2027-03-10T15:00:00Z");
    let back = tick(&table.rows, &world.state(), &audience, true, now);
    assert!(back.create.is_empty(), "{:?}", created(&back));
}

#[test]
fn e_10_a_reminder_the_pc_slept_through_is_sent_not_planned_again() {
    let world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, false, world.now);
    // The PC wakes an hour after D-7: the D-7 rows go out late, and the D-14 rows they repeat are
    // withdrawn. Nothing is planned again.
    let change = tick(&table.rows, &world.state(), &audience, false, ts("2027-03-03T16:00:00Z"));
    let at = |ids: &[kotev_domain::ids::NotificationId]| -> BTreeSet<UtcMillis> {
        ids.iter().map(|id| table.rows.iter().find(|r| r.notification_id == *id).unwrap().slot.scheduled_at).collect()
    };
    let sent: Vec<_> = change.send.iter().map(|d| d.notification_id).collect();
    assert_eq!(at(&sent), [ts("2027-03-03T15:00:00Z")].into());
    assert_eq!(at(&change.cancel), [ts("2027-02-24T15:00:00Z")].into());
    assert!(change.create.is_empty(), "{change:?}");
}

#[test]
fn dedupe_a_deadline_moved_away_and_back_gets_fresh_keys() {
    let mut world = lagos_world();
    let audience = authority_in(&world, LAGOS);
    let mut table = Table::default();
    table.tick(&world.state(), &audience, false, world.now);
    let original: BTreeSet<_> = table.rows.iter().map(|r| r.slot).collect();

    move_deadline(&mut world, "2027-03-18T15:00:00Z");
    table.tick(&world.state(), &audience, false, world.now);
    move_deadline(&mut world, "2027-03-10T15:00:00Z");
    let back = tick(&table.rows, &world.state(), &audience, false, world.now);

    assert_eq!(back.create.iter().map(|r| r.slot).collect::<BTreeSet<_>>(), original);
    assert!(back.create.iter().all(|r| r.generation == 1));
    table.apply(&back, world.now);
    assert_eq!(table.with_status(NotificationStatus::Scheduled).len(), original.len());
}

#[test]
fn dedupe_key_has_a_fixed_format() {
    let tender_id: WorkpackId = workpack(70);
    let recipient = id(1);
    let milestone: MilestoneId = id(90);
    let slot = Slot {
        scheduled_at: ts("2027-02-24T15:00:00Z"),
        tender_id,
        deadline_at: ts("2027-03-10T15:00:00Z"),
        reminder: Reminder::Deadline,
        channel: Channel::Email,
        recipient,
    };
    assert_eq!(
        dedupe_key(&slot, 0),
        format!("{tender_id}/N-01/deadline/1804690800000/email/{recipient}/1803481200000/0")
    );
    let milestone_sms = Slot { reminder: Reminder::Milestone(milestone), channel: Channel::Sms, ..slot };
    assert_eq!(
        NewRow { slot: milestone_sms, generation: 2 }.dedupe_key(),
        format!("{tender_id}/N-03/{milestone}/1804690800000/sms/{recipient}/1803481200000/2")
    );
}

// ---- quiet hours ------------------------------------------------------------------------

#[test]
fn quiet_hours_start_at_21_and_end_at_7_in_the_recipient_zone() {
    let deadline = World::deadline();
    let lagos = tz(LAGOS);
    // 20:59 and 07:00 WAT are allowed.
    assert_eq!(sms_time(ts("2027-03-01T19:59:00Z"), &lagos, &deadline), ts("2027-03-01T19:59:00Z"));
    assert_eq!(sms_time(ts("2027-03-01T06:00:00Z"), &lagos, &deadline), ts("2027-03-01T06:00:00Z"));
    // 21:00 WAT waits for 07:00 the next morning; 06:59 WAT waits for 07:00 the same morning.
    assert_eq!(sms_time(ts("2027-03-01T20:00:00Z"), &lagos, &deadline), ts("2027-03-02T06:00:00Z"));
    assert_eq!(sms_time(ts("2027-03-01T05:59:00Z"), &lagos, &deadline), ts("2027-03-01T06:00:00Z"));
}

#[test]
fn quiet_hours_do_not_apply_in_the_final_24_hours() {
    // Deadline 02:00 WAT on 10 March. The final day starts at 02:00 WAT on 9 March.
    let deadline = Deadline { at: ts("2027-03-10T01:00:00Z"), tz: tz(LAGOS) };
    let lagos = tz(LAGOS);
    assert_eq!(sms_time(ts("2027-03-09T01:00:00Z"), &lagos, &deadline), ts("2027-03-09T01:00:00Z"));
    assert_eq!(sms_time(ts("2027-03-09T00:59:00Z"), &lagos, &deadline), ts("2027-03-09T06:00:00Z"));
}

#[test]
fn quiet_hours_follow_the_recipient_zone_not_the_tender_zone() {
    // 18:30 in Lagos is 21:30 in Dubai.
    let deadline = World::deadline();
    assert_eq!(sms_time(ts("2027-03-01T17:30:00Z"), &tz("Asia/Dubai"), &deadline), ts("2027-03-02T03:00:00Z"));
}

#[test]
fn quiet_hours_end_at_7_local_on_a_spring_forward_night() {
    // 00:30 GMT on 28 March 2027 waits for 07:00 BST, which is 06:00 UTC.
    let deadline = Deadline { at: ts("2027-04-30T11:00:00Z"), tz: tz("Europe/London") };
    assert_eq!(sms_time(ts("2027-03-28T00:30:00Z"), &tz("Europe/London"), &deadline), ts("2027-03-28T06:00:00Z"));
}

// ---- properties -------------------------------------------------------------------------

const ZONES: [&str; 7] = [
    "Europe/London",
    "America/New_York",
    "Australia/Sydney",
    "Africa/Lagos",
    "Asia/Kolkata",
    "America/Sao_Paulo",
    "Pacific/Auckland",
];

fn local(at: UtcMillis, zone: &str) -> DateTime {
    Timestamp::from_millisecond(at.get()).unwrap().to_zoned_datetime(TimeZone::get(zone).unwrap()).datetime()
}

fn deadline_at(zone: &str, local_time: DateTime) -> Deadline {
    let zoned = local_time.to_zoned_datetime(TimeZone::get(zone).unwrap()).unwrap();
    Deadline { at: UtcMillis::new(zoned.timestamp().as_millisecond()).unwrap(), tz: tz(zone) }
}

fn any_local_time(hours: std::ops::Range<i8>) -> impl Strategy<Value = DateTime> {
    (2025i16..2036, 1i8..=12, 1i8..=28, hours, 0i8..60)
        .prop_map(|(y, mo, d, h, mi)| jiff::civil::date(y, mo, d).at(h, mi, 0, 0))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// For any deadline in business hours, in any of these zones, each D-n reminder is n calendar
    /// days earlier at the same wall-clock time.
    #[test]
    fn n01_for_any_deadline_d_n_keeps_the_wall_clock_time(zone in 0..ZONES.len(), when in any_local_time(8..21)) {
        let zone = ZONES[zone];
        let deadline = deadline_at(zone, when);
        let locals: Vec<DateTime> =
            deadline_reminder_times(&deadline, &tz(zone)).iter().map(|t| local(*t, zone)).collect();
        for days in [14, 7, 3, 1] {
            let expected = when.checked_sub(Span::new().days(days)).unwrap();
            prop_assert!(locals.contains(&expected), "{zone} {when}: no D-{days} at {expected} in {locals:?}");
        }
    }

    /// Lagos has no daylight saving, so every D-n reminder is exactly n times 24 hours early.
    #[test]
    fn n01_in_a_zone_without_daylight_saving_d_n_is_n_whole_days(when in any_local_time(0..24)) {
        let deadline = deadline_at(LAGOS, when);
        let times = deadline_reminder_times(&deadline, &tz(LAGOS));
        for (time, days) in times.iter().zip([14i64, 7, 3, 1]) {
            prop_assert_eq!(deadline.at.get() - time.get(), days * 86_400_000);
        }
    }

    /// For any instant, zone and deadline, a deferred SMS lands at 07:00 to 20:59 local or inside
    /// the final day, never earlier than planned and never after the deadline.
    #[test]
    fn quiet_hours_for_any_instant_the_sms_lands_outside_them(
        tender_zone in 0..ZONES.len(),
        recipient_zone in 0..ZONES.len(),
        deadline_local in any_local_time(0..24),
        hours_before in 1i64..(20 * 24),
    ) {
        let deadline = deadline_at(ZONES[tender_zone], deadline_local);
        let at = UtcMillis::new(deadline.at.get() - hours_before * 3_600_000).unwrap();
        let recipient = ZONES[recipient_zone];
        let sent = sms_time(at, &tz(recipient), &deadline);
        let hour = local(sent, recipient).hour();
        let day_before = local(deadline.at, ZONES[tender_zone]).checked_sub(Span::new().days(1)).unwrap();
        let final_day_start = deadline_at(ZONES[tender_zone], day_before).at;
        prop_assert!(sent >= at);
        prop_assert!(sent < deadline.at, "{at:?} moved to {sent:?}, past the deadline");
        prop_assert!((7..21).contains(&hour) || sent >= final_day_start, "{recipient} hour {hour}");
    }

    /// For any deadline, any move and any clock, a second tick at the same instant changes nothing.
    #[test]
    fn e_02_a_second_tick_changes_nothing(
        first_offset_hours in 24i64..(40 * 24),
        second_offset_hours in 24i64..(40 * 24),
        now_offset_hours in 0i64..(40 * 24),
        critical in any::<bool>(),
        sms in any::<bool>(),
    ) {
        let start = ts("2027-01-10T09:00:00Z").get();
        let at = |hours: i64| UtcMillis::new(start + hours * 3_600_000).unwrap();
        let mut world = confirmed(Deadline { at: at(first_offset_hours), tz: tz(LAGOS) });
        if critical {
            set_critical(&mut world);
        }
        let audience = authority_in(&world, LAGOS);
        let mut table = Table::default();
        table.tick(&world.state(), &audience, sms, world.now);

        if second_offset_hours != first_offset_hours {
            let change_id: DeadlineChangeId = world.fresh();
            let deadline = Deadline { at: at(second_offset_hours), tz: tz(LAGOS) };
            world.write(world.authority, EventBody::DeadlineChanged(DeadlineChanged { change_id, deadline, source_doc_id: None }));
        }
        let now = at(now_offset_hours);
        let planned = plan(&world.state(), &audience, sms);
        table.tick(&world.state(), &audience, sms, now);
        let again = tick(&table.rows, &world.state(), &audience, sms, now);
        prop_assert!(again.cancel.is_empty() && again.escalate.is_empty() && again.create.is_empty(), "{again:?}");
        for row in table.rows.iter().filter(|r| r.status == NotificationStatus::Scheduled) {
            prop_assert!(planned.contains(&row.slot), "a scheduled row outside the plan survived");
        }
    }
}
