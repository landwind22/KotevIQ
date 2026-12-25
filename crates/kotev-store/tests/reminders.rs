//! The reminder rows and their send log: one tick's decisions stored in one transaction, a claim
//! that exactly one sender wins, and each attempt recorded with its outcome and never its message.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeSet;
use std::sync::{Arc, Barrier};

use common::{KEY, TempStore, raw, service, temp_store};
use kotev_app::ports::{PortError, PortErrorKind};
use kotev_domain::event::{EventBody, MilestoneSet};
use kotev_domain::ids::{MilestoneId, NotificationId, WorkpackId};
use kotev_domain::notification::{CLAIM_LEASE_MS, NotificationStatus};
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;
use kotev_store::{LoggedAttempt, NewReminder, ReminderAttempt, ReminderRow, ReminderSlot, StagedKind, Store};
use kotev_testkit::World;
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{id, text, ts, workpack};

const TENDER: u64 = 70;
const OTHER_TENDER: u64 = 80;
const PLANNED_AT: &str = "2027-02-01T09:00:00Z";
const D7: &str = "2027-03-03T15:00:00Z";

fn plus(at: UtcMillis, ms: i64) -> UtcMillis {
    UtcMillis::new(at.get() + ms).unwrap()
}

/// A store with two tenders: the scripted world's, confirmed and with a milestone, and a draft
/// in another Work Pack.
fn two_tenders() -> (TempStore, World, MilestoneId) {
    let mut world = World::new();
    world.create_tender().confirm_deadline();
    let milestone_id: MilestoneId = world.fresh();
    world.write(
        world.authority,
        EventBody::MilestoneSet(MilestoneSet {
            milestone_id,
            name: text("Draft ready"),
            due_at: ts("2027-03-03T09:00:00Z"),
            channels: BTreeSet::from([Channel::Email]),
        }),
    );
    let t = temp_store();
    service(t.store.clone(), world.now).receive(world.workpack_id, world.events.clone()).unwrap();
    raw(&t.path)
        .execute(
            "INSERT INTO tender (tender_id, org_id, title, status, critical, key_epoch, created_at)
             VALUES (?1, ?2, 'Water Treatment Works', 'draft', 0, 1, 0)",
            [other_workpack().to_string(), id::<kotev_domain::ids::OrgId>(71).to_string()],
        )
        .unwrap();
    (t, world, milestone_id)
}

fn other_workpack() -> WorkpackId {
    workpack(OTHER_TENDER)
}

/// A tender's ID is its Work Pack's: the scripted world's for `TENDER`, the other one else.
fn tender(n: u64) -> WorkpackId {
    if n == TENDER { World::new().create_tender().workpack_id } else { workpack(n) }
}

fn slot(tender: u64, at: &str, channel: Channel, milestone_id: Option<MilestoneId>) -> ReminderSlot {
    ReminderSlot {
        scheduled_at: ts(at),
        tender_id: self::tender(tender),
        deadline_at: World::deadline().at,
        milestone_id,
        channel,
        recipient: id(1),
    }
}

fn new(slot: ReminderSlot, generation: u32) -> NewReminder {
    let subject = slot.milestone_id.map_or_else(|| "deadline".to_owned(), |m| m.to_string());
    let key = format!("{}/{subject}/{:?}/{}/{generation}", slot.tender_id, slot.channel, slot.scheduled_at.get());
    NewReminder { slot, generation, dedupe_key: key }
}

/// The one row of the Work Pack for this slot and generation.
fn row(store: &Store, workpack_id: WorkpackId, slot: ReminderSlot, generation: u32) -> ReminderRow {
    let rows = store.reminders(workpack_id).unwrap();
    let found: Vec<_> = rows.iter().filter(|r| r.slot == slot && r.generation == generation).collect();
    assert_eq!(found.len(), 1, "one row for {slot:?} generation {generation}: {rows:#?}");
    *found[0]
}

fn sent(route: &'static str, reference: &'static str) -> ReminderAttempt<'static> {
    ReminderAttempt { route: Some(route), late: false, outcome: Ok(reference) }
}

#[test]
fn e_02_a_tick_applied_twice_leaves_the_same_table() {
    let (t, world, milestone) = two_tenders();
    let (store, workpack) = (&t.store, world.workpack_id);
    let email = slot(TENDER, D7, Channel::Email, None);
    let push = slot(TENDER, D7, Channel::Push, None);
    let n03 = slot(TENDER, "2027-03-02T09:00:00Z", Channel::Email, Some(milestone));
    let create = [new(email, 0), new(push, 0), new(n03, 0)];

    store.apply_reminder_tick(&[], &[], &create, ts(PLANNED_AT)).unwrap();
    let first = store.reminders(workpack).unwrap();
    store.apply_reminder_tick(&[], &[], &create, ts(PLANNED_AT)).unwrap();
    assert_eq!(store.reminders(workpack).unwrap(), first, "the same rows, under the same IDs");
    assert_eq!(first.len(), 3, "{first:#?}");
    for slot in [email, push, n03] {
        assert_eq!(row(store, workpack, slot, 0).status, NotificationStatus::Scheduled);
    }

    // The push send failed, then a tick cancels the email row, escalates the push row and plans
    // the email slot again under the next generation. Applied twice, the table is the same.
    let push_id = row(store, workpack, push, 0).notification_id;
    let at = ts(D7);
    let claim = store.claim_reminder(push_id, at).unwrap().unwrap();
    let failed = ReminderAttempt {
        route: Some("push"),
        late: false,
        outcome: Err(PortError::new(PortErrorKind::Unavailable, "push gateway")),
    };
    store.record_reminder_attempt(claim, &failed, NotificationStatus::Failed { retry_at: plus(at, 60_000) }).unwrap();
    let email_id = row(store, workpack, email, 0).notification_id;
    let next = [new(email, 1)];
    store.apply_reminder_tick(&[email_id], &[push_id], &next, plus(at, 1)).unwrap();
    let once = store.reminders(workpack).unwrap();
    store.apply_reminder_tick(&[email_id], &[push_id], &next, plus(at, 1)).unwrap();
    assert_eq!(store.reminders(workpack).unwrap(), once);
    assert_eq!(once.len(), 4, "{once:#?}");
    assert_eq!(row(store, workpack, email, 0).status, NotificationStatus::Cancelled);
    assert_eq!(row(store, workpack, push, 0).status, NotificationStatus::Escalated);
    assert_eq!(row(store, workpack, email, 1).status, NotificationStatus::Scheduled);
    assert_eq!(row(store, workpack, n03, 0).status, NotificationStatus::Scheduled);
}

#[test]
fn e_02_a_tick_leaves_a_row_another_sender_holds() {
    // The tick read the row as scheduled; another sender claimed it before the tick was applied.
    let (t, world, _) = two_tenders();
    let (store, workpack) = (&t.store, world.workpack_id);
    let email = slot(TENDER, D7, Channel::Email, None);
    store.apply_reminder_tick(&[], &[], &[new(email, 0)], ts(PLANNED_AT)).unwrap();
    let id = row(store, workpack, email, 0).notification_id;
    store.claim_reminder(id, ts(D7)).unwrap().unwrap();
    store.apply_reminder_tick(&[id], &[id], &[], plus(ts(D7), 1)).unwrap();
    assert_eq!(row(store, workpack, email, 0).status, NotificationStatus::Sending { claimed_at: ts(D7) });
}

#[test]
fn e_10_two_senders_on_one_store_file_claim_a_reminder_and_exactly_one_wins() {
    // The app's scheduler and the headless run each open the store file. Every row is claimed
    // by both at the same instant; each row goes to exactly one of them.
    let (t, world, _) = two_tenders();
    let create: Vec<NewReminder> = (0..20)
        .map(|n| {
            new(ReminderSlot { scheduled_at: plus(ts(D7), n * 60_000), ..slot(TENDER, D7, Channel::Email, None) }, 0)
        })
        .collect();
    t.store.apply_reminder_tick(&[], &[], &create, ts(PLANNED_AT)).unwrap();
    let ids: Vec<NotificationId> =
        t.store.reminders(world.workpack_id).unwrap().iter().map(|r| r.notification_id).collect();
    assert_eq!(ids.len(), 20);
    let now = plus(ts(D7), 30 * 60_000);
    let other = Arc::new(Store::open(&t.path, &KEY, Arc::new(FakeDigest)).unwrap());
    let barrier = Arc::new(Barrier::new(2));
    let senders: Vec<_> = [t.store.clone(), other]
        .into_iter()
        .map(|store| {
            let (ids, barrier) = (ids.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                ids.iter().map(|id| store.claim_reminder(*id, now).unwrap().is_some()).collect::<Vec<bool>>()
            })
        })
        .collect();
    let won: Vec<Vec<bool>> = senders.into_iter().map(|sender| sender.join().unwrap()).collect();
    for (n, id) in ids.iter().enumerate() {
        assert_eq!(won.iter().filter(|w| w[n]).count(), 1, "row {id}: {won:?}");
    }
    assert_eq!(t.store.claim_reminder(ids[0], now).unwrap(), None, "a held row is not claimed again");
}

#[test]
fn e_10_a_claim_that_lapsed_is_taken_over_and_only_its_new_holder_moves_the_row() {
    let (t, world, _) = two_tenders();
    let (store, workpack) = (&t.store, world.workpack_id);
    let email = slot(TENDER, D7, Channel::Email, None);
    store.apply_reminder_tick(&[], &[], &[new(email, 0)], ts(PLANNED_AT)).unwrap();
    let id = row(store, workpack, email, 0).notification_id;
    let at = ts(D7);

    let first = store.claim_reminder(id, at).unwrap().expect("a scheduled row is claimed");
    assert_eq!(row(store, workpack, email, 0).status, NotificationStatus::Sending { claimed_at: at });
    assert_eq!(store.claim_reminder(id, plus(at, CLAIM_LEASE_MS - 1)).unwrap(), None, "a live claim holds");
    let lapsed = plus(at, CLAIM_LEASE_MS);
    let second = store.claim_reminder(id, lapsed).unwrap().expect("a lapsed claim is taken over");

    // The first sender comes back after all: its attempt is logged, the row stays with the second.
    store.record_reminder_attempt(first, &sent("email", "ref-1"), NotificationStatus::Sent).unwrap();
    assert_eq!(row(store, workpack, email, 0).status, NotificationStatus::Sending { claimed_at: lapsed });
    store.record_reminder_attempt(second, &sent("email", "ref-2"), NotificationStatus::Sent).unwrap();
    assert_eq!(row(store, workpack, email, 0).status, NotificationStatus::Sent);
    let refs: Vec<_> = store.reminder_log(id).unwrap().into_iter().map(|a| (a.at, a.outcome)).collect();
    assert_eq!(refs, [(at, Ok("ref-1".to_owned())), (lapsed, Ok("ref-2".to_owned()))]);
    assert_eq!(store.claim_reminder(id, plus(lapsed, CLAIM_LEASE_MS)).unwrap(), None, "a sent row is never claimed");
}

#[test]
fn e_10_a_failed_attempt_is_stored_with_its_retry_time_and_logged_without_its_message() {
    let (t, world, _) = two_tenders();
    let (store, workpack) = (&t.store, world.workpack_id);
    let email = slot(TENDER, D7, Channel::Email, None);
    store.apply_reminder_tick(&[], &[], &[new(email, 0)], ts(PLANNED_AT)).unwrap();
    let id = row(store, workpack, email, 0).notification_id;
    let (at, retry_at) = (ts(D7), plus(ts(D7), 15 * 60_000));

    let claim = store.claim_reminder(id, at).unwrap().unwrap();
    let refused = store.record_reminder_attempt(claim, &sent("email", "ref-1"), NotificationStatus::Scheduled);
    assert_eq!(refused.unwrap_err().kind, PortErrorKind::Invalid, "a send ends sent, failed or escalated");
    let timeout = PortError::new(PortErrorKind::Unavailable, "smtp timeout");
    let failed = ReminderAttempt { route: Some("email"), late: true, outcome: Err(timeout) };
    store.record_reminder_attempt(claim, &failed, NotificationStatus::Failed { retry_at }).unwrap();
    assert_eq!(row(store, workpack, email, 0).status, NotificationStatus::Failed { retry_at });

    let retry = store.claim_reminder(id, retry_at).unwrap().expect("a failed row is claimed again");
    store.record_reminder_attempt(retry, &sent("email", "ref-2"), NotificationStatus::Sent).unwrap();
    assert_eq!(row(store, workpack, email, 0).status, NotificationStatus::Sent);
    assert_eq!(
        store.reminder_log(id).unwrap(),
        [
            LoggedAttempt {
                at,
                route: Some("email".into()),
                late: true,
                outcome: Err("unavailable: smtp timeout".into()),
                device_id: None,
            },
            LoggedAttempt {
                at: retry_at,
                route: Some("email".into()),
                late: false,
                outcome: Ok("ref-2".into()),
                device_id: None,
            },
        ]
    );
}

#[test]
fn uc_02_a_work_pack_lists_only_its_own_reminders_and_a_tick_moves_only_its_rows() {
    let (t, world, _) = two_tenders();
    let store = &t.store;
    let ours = [slot(TENDER, D7, Channel::Email, None), slot(TENDER, D7, Channel::Push, None)];
    let theirs = [slot(OTHER_TENDER, D7, Channel::Email, None), slot(OTHER_TENDER, D7, Channel::Push, None)];
    let create: Vec<NewReminder> = ours.iter().chain(&theirs).map(|s| new(*s, 0)).collect();
    store.apply_reminder_tick(&[], &[], &create, ts(PLANNED_AT)).unwrap();

    let tenders = |workpack: WorkpackId| -> Vec<WorkpackId> {
        store.reminders(workpack).unwrap().iter().map(|r| r.slot.tender_id).collect()
    };
    assert_eq!(tenders(world.workpack_id), [tender(TENDER), tender(TENDER)]);
    assert_eq!(tenders(other_workpack()), [tender(OTHER_TENDER), tender(OTHER_TENDER)]);

    let our_ids: Vec<_> = store.reminders(world.workpack_id).unwrap().iter().map(|r| r.notification_id).collect();
    store.apply_reminder_tick(&our_ids, &[], &[], ts(D7)).unwrap();
    assert!(store.reminders(world.workpack_id).unwrap().iter().all(|r| r.status == NotificationStatus::Cancelled));
    assert!(store.reminders(other_workpack()).unwrap().iter().all(|r| r.status == NotificationStatus::Scheduled));
}

#[test]
fn c_12_the_reminder_tables_have_no_column_for_a_message_or_an_address() {
    let t = temp_store();
    let conn = raw(&t.path);
    let columns = |table: &str| -> Vec<String> {
        let mut stmt = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')")).unwrap();
        stmt.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert_eq!(
        columns("notification"),
        [
            "notification_id",
            "tender_id",
            "milestone_id",
            "code",
            "channel",
            "recipient_key",
            "deadline_at",
            "scheduled_at",
            "generation",
            "status",
            "claimed_at",
            "retry_at",
            "dedupe_key"
        ]
    );
    assert_eq!(
        columns("reminder_log"),
        [
            "attempt_id",
            "notification_id",
            "attempt_no",
            "sent_at",
            "delivered_at",
            "late",
            "route",
            "provider_ref",
            "error",
            "device_id"
        ]
    );
    assert_eq!(
        columns("staged_trigger"),
        ["trigger_id", "notification_id", "kind", "external_ref", "staged_at", "withdrawn_at"]
    );
}

#[test]
fn e_02_a_staged_copy_is_recorded_and_withdrawn_when_the_row_is_cancelled() {
    let (t, world, _) = two_tenders();
    let (store, workpack) = (&t.store, world.workpack_id);
    let push = slot(TENDER, D7, Channel::Push, None);
    store.apply_reminder_tick(&[], &[], &[new(push, 0)], ts(PLANNED_AT)).unwrap();
    let id = row(store, workpack, push, 0).notification_id;
    let sequence = id.to_string();

    let staged = store.stage_trigger(id, StagedKind::Ntfy, &sequence, ts(PLANNED_AT)).unwrap();
    assert_eq!(staged.notification_id, id);
    assert_eq!(staged.kind, StagedKind::Ntfy);
    assert_eq!(staged.external_ref, sequence);
    assert_eq!(staged.withdrawn_at, None);
    let again = store.stage_trigger(id, StagedKind::Ntfy, &sequence, plus(ts(PLANNED_AT), 1)).unwrap();
    assert_eq!(again.trigger_id, staged.trigger_id, "staging the same copy twice keeps one row");
    assert_eq!(store.live_staged_triggers(workpack).unwrap(), std::slice::from_ref(&staged));

    store.apply_reminder_tick(&[id], &[], &[], ts(D7)).unwrap();
    assert!(store.withdraw_trigger(StagedKind::Ntfy, &sequence, ts(D7)).unwrap());
    assert!(!store.withdraw_trigger(StagedKind::Ntfy, &sequence, plus(ts(D7), 1)).unwrap(), "already withdrawn");
    assert_eq!(store.live_staged_triggers(workpack).unwrap(), [] as [kotev_store::StagedTrigger; 0]);

    let restaged = store.stage_trigger(id, StagedKind::Ntfy, &sequence, plus(ts(D7), 2)).unwrap();
    assert_eq!(restaged.trigger_id, staged.trigger_id, "the unique copy is reopened rather than duplicated");
    assert_eq!(restaged.withdrawn_at, None);
    assert_eq!(store.live_staged_triggers(workpack).unwrap().len(), 1);
}
