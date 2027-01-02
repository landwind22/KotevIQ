//! The event store, the outbox and the commit: replay, atomicity, idempotence, late events.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use common::{Rail, count, dump, raw, scripted_tender, service, temp_store};
use kotev_app::ports::{
    Commit, Digest, PortError, PortErrorKind, ReadinessCalculator, SectionFiles as _, WorkPackStore,
};
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{
    EventBody, ImportedForPolish, OutcomeRecorded, RecordedEvent, RequirementsExtracted, SectionReassigned,
    ShredReason, Superseded, TenderCreated, TenderShredRequested,
};
use kotev_domain::fold::Fold;
use kotev_domain::tender::{DocKind, Outcome, RequirementStatus, Sha256Hex, Supersession};
use kotev_domain::time::UtcMillis;
use kotev_store::{MORE_WAIT, Store};
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{event, evidence, sha, text, ts, workpack};
use kotev_testkit::{ReqSpec, World};

fn now() -> UtcMillis {
    ts("2027-02-01T12:00:00Z")
}

/// Commits `new` on top of `held`, as the service would after folding both.
fn commit_after(store: &dyn WorkPackStore, world: &World, held: &[RecordedEvent], new: &[RecordedEvent], upload: bool) {
    commit_with_audit(store, world, held, new, upload, &[]);
}

fn commit_with_audit(
    store: &dyn WorkPackStore,
    world: &World,
    held: &[RecordedEvent],
    new: &[RecordedEvent],
    upload: bool,
    audit: &[AuditEntry],
) {
    let fold = Fold::of(held.iter().chain(new));
    let readiness = Rail.compute(&fold.state, now());
    store
        .commit(Commit {
            workpack_id: world.workpack_id,
            new_events: new,
            upload,
            fold: &fold,
            readiness: &readiness,
            change: None,
            audit,
            held_at: now(),
            pages: None,
        })
        .unwrap();
}

/// Stops in the middle of a write, where the audit log is sealed, until the test lets it go on.
struct StopsOnce {
    here: mpsc::Sender<()>,
    go_on: Mutex<Option<mpsc::Receiver<()>>>,
}

impl Digest for StopsOnce {
    fn sha256(&self, bytes: &[u8]) -> Sha256Hex {
        let go_on = self.go_on.lock().unwrap().take();
        if let Some(go_on) = go_on {
            self.here.send(()).unwrap();
            go_on.recv().unwrap();
        }
        FakeDigest.sha256(bytes)
    }
}

/// The person was told that nothing waits, and a command of the other window writes at that moment.
#[test]
fn uc_13_a_store_that_is_closed_for_good_counts_the_write_that_was_under_way() {
    let world = scripted_tender();
    let dir = tempfile::tempdir().unwrap();
    let (here, stopped) = mpsc::channel();
    let (go, go_on) = mpsc::channel();
    let digest = Arc::new(StopsOnce { here, go_on: Mutex::new(Some(go_on)) });
    let store = Store::open(&dir.path().join("kotev.db"), &common::KEY, digest).unwrap();
    let audit = [common::audit_entry(1)];
    std::thread::scope(|threads| {
        threads.spawn(|| commit_with_audit(&store, &world, &[], &world.events[..1], true, &audit));
        stopped.recv().unwrap();
        let closing = threads.spawn(|| store.close_for_good(Some(0)));
        std::thread::sleep(Duration::from_millis(200));
        go.send(()).unwrap();
        assert_eq!(closing.join().unwrap(), Err(MORE_WAIT));
    });
    assert_eq!(store.events(world.workpack_id).unwrap().len(), 1, "the store is still open");
    store.close_for_good(Some(1)).unwrap();
    assert!(store.is_sealed());
    store.close_for_good(Some(0)).unwrap();
}

/// A damaged store must not keep its data for ever.
#[test]
fn uc_13_a_store_that_cannot_count_what_waits_is_closed_only_for_a_person_who_knows_that() {
    let t = temp_store();
    raw(&t.path).execute_batch("DROP TABLE outbox").unwrap();
    assert!(t.store.close_for_good(Some(0)).is_err());
    assert!(!t.store.is_sealed());
    t.store.close_for_good(None).unwrap();
    assert!(t.store.is_sealed());
}

#[test]
fn replay_rebuilding_the_read_models_from_events_gives_the_live_state() {
    let world = scripted_tender();
    assert_eq!(world.events.len(), 30);
    let live = temp_store();
    let pc = service(live.store.clone(), now());
    for event in &world.events {
        let report = pc.receive(world.workpack_id, vec![event.clone()]).unwrap();
        assert!(report.rejected.is_empty() && report.waiting.is_empty(), "every scripted event applies");
    }
    let conn = raw(&live.path);
    let live_dump = dump(&conn);
    let rows: BTreeMap<&str, usize> = live_dump.iter().map(|(table, rows)| (*table, rows.len())).collect();
    let expected = BTreeMap::from([
        ("approval", 1),
        ("deadline_change", 1),
        ("evidence_link", 4),
        ("milestone", 1),
        ("missing_item", 3),
        ("readiness_line", 4),
        ("removed_device", 1),
        ("requirement", 6),
        ("requirement_share", 1),
        ("review_decision", 2),
        ("section", 2),
        ("section_version", 3),
        ("tender", 1),
        ("tender_document", 2),
    ]);
    assert_eq!(rows, expected);
    assert_eq!(count(&conn, "SELECT count(*) FROM requirement WHERE superseded = 'replaced'"), 1);
    assert_eq!(count(&conn, "SELECT count(*) FROM requirement WHERE superseded = 'withdrawn'"), 1);
    assert_eq!(count(&conn, "SELECT count(*) FROM tender WHERE status = 'closed' AND outcome = 'won'"), 1);

    conn.execute_batch("DELETE FROM tender").unwrap();
    assert!(dump(&conn).values().all(Vec::is_empty), "dropping the tender drops every read model");
    pc.rebuild(world.workpack_id).unwrap();
    assert_eq!(dump(&conn), live_dump);

    let other = temp_store();
    service(other.store.clone(), now()).receive(world.workpack_id, world.events.clone()).unwrap();
    assert_eq!(dump(&raw(&other.path)), live_dump, "a PC that receives the whole log at once agrees");
}

#[test]
fn fr_03_a_section_that_changes_hands_changes_its_owner_in_the_store_and_a_rebuild_agrees() {
    let (mut world, _) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let live = temp_store();
    let pc = service(live.store.clone(), now());
    pc.receive(world.workpack_id, world.events.clone()).unwrap();
    // The new owner already owns Finance: one person may hold several sections.
    let body = SectionReassigned { section_id: world.hse_section, to_key_id: world.finance_lead };
    world.write(world.authority, EventBody::SectionReassigned(body));
    let report = pc.receive(world.workpack_id, vec![world.events.last().unwrap().clone()]).unwrap();
    assert!(report.rejected.is_empty() && report.waiting.is_empty());

    let conn = raw(&live.path);
    let owners = format!("SELECT count(*) FROM section WHERE owner_key_id = '{}'", world.finance_lead);
    assert_eq!(count(&conn, &owners), 2);
    let live_dump = dump(&conn);
    conn.execute_batch("DELETE FROM tender").unwrap();
    pc.rebuild(world.workpack_id).unwrap();
    assert_eq!(dump(&conn), live_dump);
}

#[test]
fn the_readiness_trend_gets_a_row_only_when_a_section_changes() {
    let world = scripted_tender();
    let t = temp_store();
    let pc = service(t.store.clone(), now());
    for event in &world.events {
        pc.receive(world.workpack_id, vec![event.clone()]).unwrap();
    }
    let conn = raw(&t.path);
    let mut stmt = conn
        .prepare("SELECT section_id, score_bp, band, gate_open FROM readiness_snapshot ORDER BY snapshot_id")
        .unwrap();
    let points: Vec<(String, i64, String, i64)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let hse = world.hse_section.to_string();
    let hse_points: Vec<_> = points.iter().filter(|p| p.0 == hse).collect();
    assert!(hse_points.len() >= 2, "the HSE score moved during the bid");
    for section in [world.hse_section.to_string(), world.finance_section.to_string()] {
        let series: Vec<_> = points.iter().filter(|p| p.0 == section).collect();
        assert!(series.windows(2).all(|pair| pair[0] != pair[1]), "no two consecutive points are equal");
    }
    pc.rebuild(world.workpack_id).unwrap();
    assert_eq!(count(&conn, "SELECT count(*) FROM readiness_snapshot"), i64::try_from(points.len()).unwrap());
}

#[test]
fn t_01_a_version_refused_after_a_late_event_leaves_the_read_model() {
    let (mut w, _) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    // Two PCs write offline. The Authority's import sorts first, so the publish is refused.
    let import = w.draft(w.authority, EventBody::ImportedForPolish(ImportedForPolish { round: 1 })).unwrap();
    let body = w.version_body(w.hse_section);
    let publish = w.draft(w.hse_lead, EventBody::SectionVersionPublished(body)).unwrap();

    let t = temp_store();
    let pc = service(t.store.clone(), now());
    pc.receive(w.workpack_id, w.events.clone()).unwrap();
    pc.receive(w.workpack_id, vec![publish.clone()]).unwrap();
    let conn = raw(&t.path);
    assert_eq!(count(&conn, "SELECT count(*) FROM section_version"), 1);

    pc.receive(w.workpack_id, vec![import.clone()]).unwrap();
    assert_eq!(count(&conn, "SELECT count(*) FROM section_version"), 0);
    assert_eq!(count(&conn, "SELECT count(*) FROM tender WHERE status = 'with_authority'"), 1);
    assert_eq!(t.store.events(w.workpack_id).unwrap().len(), w.events.len() + 2, "the refused event is kept");

    let other = temp_store();
    let all: Vec<RecordedEvent> = w.events.iter().cloned().chain([import, publish]).collect();
    service(other.store.clone(), now()).receive(w.workpack_id, all).unwrap();
    assert_eq!(dump(&raw(&other.path)), dump(&conn));
}

#[test]
fn t_07_a_supersession_refused_after_a_late_event_is_undone_without_an_update() {
    let (mut w, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    w.answer(w.hse_lead, w.hse_section, vec![World::entry(reqs[0], RequirementStatus::Met, vec![evidence(1, None)])])
        .unwrap();
    let addendum = w.add_document(DocKind::Addendum { addendum_no: 1 }, 5);
    let withdraw = w
        .draft(
            w.authority,
            EventBody::OutcomeRecorded(OutcomeRecorded {
                because: None,
                outcome: Outcome::Withdrawn,
                retention_days: 30,
            }),
        )
        .unwrap();
    let retire = w
        .draft(
            w.bid_manager,
            EventBody::RequirementsExtracted(RequirementsExtracted {
                doc_id: addendum,
                requirements: Vec::new(),
                superseded: vec![Superseded { req_id: reqs[0], by: Supersession::Withdrawn }],
            }),
        )
        .unwrap();

    let t = temp_store();
    let pc = service(t.store.clone(), now());
    pc.receive(w.workpack_id, w.events.clone()).unwrap();
    pc.receive(w.workpack_id, vec![retire.clone()]).unwrap();
    let conn = raw(&t.path);
    assert_eq!(count(&conn, "SELECT count(*) FROM requirement WHERE superseded = 'withdrawn'"), 1);
    // What the Authority decided on this PC is in no event, so nothing could write it again.
    conn.execute_batch(&format!(
        "INSERT INTO suggestion (suggestion_id, tender_id, req_id, round, text, anchor, origin, checks, checks_passed)
         VALUES ('s1', '{}', '{}', 1, 'text', 'Clause 1', 'own_record', '{{}}', 1);
         INSERT INTO suggestion_decision (suggestion_id, decision, decided_at) VALUES ('s1', 'rejected', 1);",
        w.workpack_id, reqs[0]
    ))
    .unwrap();

    pc.receive(w.workpack_id, vec![withdraw.clone()]).unwrap();
    assert_eq!(count(&conn, "SELECT count(*) FROM suggestion_decision"), 1, "the decision stays with its reason");
    assert_eq!(count(&conn, "SELECT count(*) FROM requirement WHERE superseded IS NULL AND status = 'met'"), 1);
    assert_eq!(count(&conn, "SELECT count(*) FROM evidence_link"), 1, "the evidence came back with the row");

    let other = temp_store();
    let all: Vec<RecordedEvent> = w.events.iter().cloned().chain([withdraw, retire]).collect();
    service(other.store.clone(), now()).receive(w.workpack_id, all).unwrap();
    assert_eq!(dump(&raw(&other.path)), dump(&conn));
}

#[test]
fn a_commit_that_fails_at_its_last_step_writes_nothing() {
    let world = scripted_tender();
    let t = temp_store();
    let conn = raw(&t.path);
    conn.execute_batch(
        "CREATE TRIGGER fail_audit BEFORE INSERT ON audit_event BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
    )
    .unwrap();
    let fold = world.fold();
    let readiness = Rail.compute(&fold.state, now());
    let audit = [AuditEntry {
        ts: now(),
        actor_key_id: world.authority,
        event_type: text("TenderCreated"),
        object_id: None,
        payload_hash: sha(9),
    }];
    let commit = Commit {
        workpack_id: world.workpack_id,
        new_events: &world.events,
        upload: true,
        fold: &fold,
        readiness: &readiness,
        change: None,
        audit: &audit,
        held_at: now(),
        pages: None,
    };

    let err = t.store.commit(commit).unwrap_err();
    assert_eq!(err, PortError::new(PortErrorKind::Conflict, "append an audit record"));
    assert_eq!(t.store.events(world.workpack_id).unwrap().len(), 0);
    assert_eq!(t.store.outbox(100).unwrap().len(), 0);
    assert!(dump(&conn).values().all(Vec::is_empty));
    assert_eq!(count(&conn, "SELECT count(*) FROM readiness_snapshot"), 0);

    conn.execute_batch("DROP TRIGGER fail_audit").unwrap();
    t.store.commit(commit).unwrap();
    assert_eq!(t.store.events(world.workpack_id).unwrap(), world.events);
}

#[test]
fn committing_the_same_events_twice_changes_nothing() {
    let world = scripted_tender();
    let t = temp_store();
    let conn = raw(&t.path);
    commit_after(t.store.as_ref(), &world, &[], &world.events, true);
    let first = (dump(&conn), t.store.events(world.workpack_id).unwrap(), t.store.outbox(1_000).unwrap());
    let snapshots = count(&conn, "SELECT count(*) FROM readiness_snapshot");

    commit_after(t.store.as_ref(), &world, &[], &world.events, true);
    assert_eq!((dump(&conn), t.store.events(world.workpack_id).unwrap(), t.store.outbox(1_000).unwrap()), first);
    assert_eq!(count(&conn, "SELECT count(*) FROM readiness_snapshot"), snapshots);
    assert_eq!(first.1, world.events, "events come back exactly as stored, in arrival order");
}

#[test]
fn the_outbox_returns_local_events_oldest_first_until_each_is_uploaded() {
    let world = scripted_tender();
    let t = temp_store();
    let (local, synced) = world.events.split_at(3);
    for n in 0..local.len() {
        commit_after(t.store.as_ref(), &world, &local[..n], &local[n..=n], true);
    }
    commit_after(t.store.as_ref(), &world, local, synced, false);

    let ids = |events: Vec<RecordedEvent>| events.iter().map(|e| e.meta.event_id).collect::<Vec<_>>();
    let local_ids = ids(local.to_vec());
    assert_eq!(ids(t.store.outbox(100).unwrap()), local_ids, "synced events never enter the outbox");
    assert_eq!(ids(t.store.outbox(1).unwrap()), local_ids[..1]);

    t.store.mark_uploaded(local_ids[0]).unwrap();
    t.store.mark_uploaded(local_ids[0]).unwrap();
    t.store.mark_uploaded(event(999_999)).unwrap();
    assert_eq!(ids(t.store.outbox(100).unwrap()), local_ids[1..]);
}

#[test]
fn an_event_of_another_work_pack_is_refused() {
    let world = scripted_tender();
    let t = temp_store();
    let mut stray = world.events[0].clone();
    stray.meta.workpack_id = workpack(77);
    let fold = Fold::default();
    let readiness = Rail.compute(&fold.state, now());
    let err = t
        .store
        .commit(Commit {
            workpack_id: world.workpack_id,
            new_events: &[stray],
            upload: true,
            fold: &fold,
            readiness: &readiness,
            change: None,
            audit: &[],
            held_at: now(),
            pages: None,
        })
        .unwrap_err();
    assert_eq!(err, PortError::new(PortErrorKind::Invalid, "an event belongs to another Work Pack"));
}

/// F5 (independent review), the tender face. A key holder opens a Work Pack of its own that
/// copies a real tender's author-chosen IDs: its sections, documents and requirements. Every
/// read-model row is keyed by its tender first, and a tender's ID is its Work Pack's, the hash
/// of its creation event, so the decoy, held first, keeps no row of the real tender out.
#[test]
fn f5_a_decoy_work_pack_reusing_a_tenders_ids_keeps_none_of_the_real_tender_out() {
    let real = scripted_tender();
    let mut decoy = World::new();
    let created = match real.events[0].payload.body.clone() {
        EventBody::TenderCreated(created) => created,
        other => panic!("the script starts with {}", other.type_name()),
    };
    decoy.write(decoy.bid_manager, EventBody::TenderCreated(TenderCreated { title: text("Decoy"), ..created }));
    let doc_id = decoy.add_document(DocKind::Main, 120);
    decoy.extract(doc_id, &[ReqSpec::pass_fail(decoy.hse_section)]);
    assert_ne!(decoy.workpack_id, real.workpack_id, "another creation event, another Work Pack");
    let real_state = real.state();
    assert!(real_state.documents.contains_key(&doc_id), "the decoy reuses the real document's ID");
    assert!(decoy.state().requirements.keys().all(|r| real_state.requirements.contains_key(r)));

    let t = temp_store();
    let pc = service(t.store.clone(), now());
    pc.receive(decoy.workpack_id, decoy.events.clone()).unwrap();
    pc.receive(real.workpack_id, real.events.clone()).unwrap();

    assert_eq!(t.store.events(real.workpack_id).unwrap().len(), real.events.len(), "the real tender is stored");
    assert_eq!(pc.view(real.workpack_id).unwrap().state, real_state);
    let conn = raw(&t.path);
    assert_eq!(count(&conn, "SELECT count(*) FROM tender"), 2);
    let both = format!("SELECT count(*) FROM tender_document WHERE doc_id = '{doc_id}'");
    assert_eq!(count(&conn, &both), 2, "one row of the document for each tender");
}

/// F5 (independent review), the event face, at the store key. An envelope's name is the hash
/// of its Work Pack and content, so no other Work Pack can hold the real event's name; and
/// even a row under that very name in another Work Pack keeps the real event out of nothing,
/// because events are keyed by Work Pack and name.
#[test]
fn f5_an_event_name_held_in_another_work_pack_never_keeps_the_real_event_out() {
    let real = scripted_tender();
    let t = temp_store();
    let pc = service(t.store.clone(), now());
    let mut squat = real.events[1].clone();
    squat.meta.workpack_id = workpack(51);
    pc.receive(workpack(51), vec![squat]).unwrap();

    pc.receive(real.workpack_id, real.events.clone()).unwrap();
    assert_eq!(t.store.events(real.workpack_id).unwrap(), real.events);
    assert_eq!(pc.view(real.workpack_id).unwrap().state, real.state());
}

/// F6 (independent review), at the store key. A version's name is the hash of its sealed
/// file, and the pull and the host check it before anything is kept. Even so, section files
/// are keyed by Work Pack and name, so a copy kept first in another Work Pack never shows in
/// this one.
#[test]
fn f6_a_version_name_kept_in_another_work_pack_never_shows_that_packs_draft() {
    let mut real = World::new();
    real.create_tender();
    let version = real.version_body(real.hse_section).version_id;
    let t = temp_store();
    t.store.keep(workpack(51), version, b"sealed by the insider", b"THE INSIDER'S TEXT").unwrap();
    t.store.keep(real.workpack_id, version, b"sealed by the HSE lead", b"the HSE lead's method statement").unwrap();

    assert!(t.store.holds(real.workpack_id, version).unwrap());
    let shown = t.store.section_draft(real.workpack_id, version).unwrap();
    assert_eq!(shown.as_deref(), Some(&b"the HSE lead's method statement"[..]));
    let theirs = t.store.section_draft(workpack(51), version).unwrap();
    assert_eq!(theirs.as_deref(), Some(&b"THE INSIDER'S TEXT"[..]), "each Work Pack keeps its own");
}

/// Finding 3 of the second review, on the real store: one name, two copies, only one of them
/// attested by the recovery key. Whichever copy a PC receives first, its store ends with the
/// attested copy and the fold it gives: the same sequencer, and the same purge.
#[test]
fn the_store_keeps_the_attested_copy_of_a_name_whichever_copy_arrived_first() {
    for take_over in [true, false] {
        let (mut w, _) = World::open_tender(|_| vec![]);
        let base = if take_over {
            let lost = w.actor(w.authority);
            w.replace_device(w.authority, kotev_testkit::fixtures::id(199));
            let base = w.events.clone();
            w.take_over(w.authority, lost.device_id, None);
            base
        } else {
            w.write(
                w.authority,
                EventBody::OutcomeRecorded(OutcomeRecorded {
                    because: None,
                    outcome: Outcome::Withdrawn,
                    retention_days: 0,
                }),
            );
            let base = w.events.clone();
            let early = TenderShredRequested { reason: ShredReason::ClientRequested };
            w.write_attested(w.authority, EventBody::TenderShredRequested(early));
            base
        };
        let attested = w.events.last().unwrap().clone();
        let plain = RecordedEvent { attestation: None, ..attested.clone() };
        let (plain_first, attested_first) = (temp_store(), temp_store());
        let pc = service(plain_first.store.clone(), now());
        pc.receive(w.workpack_id, base.iter().cloned().chain([plain.clone()]).collect()).unwrap();
        pc.receive(w.workpack_id, vec![attested.clone()]).unwrap();
        let pc = service(attested_first.store.clone(), now());
        pc.receive(w.workpack_id, base.iter().cloned().chain([attested.clone()]).collect()).unwrap();
        pc.receive(w.workpack_id, vec![plain]).unwrap();
        for temp in [&plain_first, &attested_first] {
            if take_over {
                let held = temp.store.events(w.workpack_id).unwrap();
                assert!(held.iter().any(|e| e.meta.event_id == attested.meta.event_id && e.attested()));
                assert_eq!(Fold::of(&held).sequencer, Some(kotev_testkit::fixtures::id(199)));
            } else {
                assert!(temp.store.shredded(w.workpack_id).unwrap().is_some(), "the attested early request purges");
            }
        }
        if take_over {
            assert_eq!(dump(&raw(&plain_first.path)), dump(&raw(&attested_first.path)), "and the same rows");
        }
    }
}

/// The store keeps this PC's clock at the moment it first held each event, not the author's
/// time, and a later copy of the event, even the attested one, never moves it.
#[test]
fn an_event_keeps_the_time_this_pc_first_held_it_whatever_copy_comes_later() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let lost = w.actor(w.authority);
    w.replace_device(w.authority, kotev_testkit::fixtures::id(199));
    w.take_over(w.authority, lost.device_id, None);
    let attested = w.events.last().unwrap().clone();
    let plain = RecordedEvent { attestation: None, ..attested.clone() };
    let base: Vec<RecordedEvent> = w.events[..w.events.len() - 1].to_vec();
    let temp = temp_store();
    let first = ts("2027-03-01T08:00:00Z");
    service(temp.store.clone(), first).receive(w.workpack_id, base.into_iter().chain([plain]).collect()).unwrap();
    service(temp.store.clone(), ts("2027-03-09T08:00:00Z")).receive(w.workpack_id, vec![attested.clone()]).unwrap();

    let held = temp.store.first_held(w.workpack_id).unwrap();
    assert_eq!(held.len(), w.events.len());
    assert!(held.values().all(|at| *at == first), "{held:?}");
    assert_ne!(attested.payload.written_at, first, "the author's time is not this PC's");
    assert!(
        temp.store
            .events(w.workpack_id)
            .unwrap()
            .iter()
            .any(|e| e.meta.event_id == attested.meta.event_id && e.attested())
    );
}

#[test]
fn f11_each_narrow_read_returns_what_filtering_every_event_returns() {
    let w = scripted_tender();
    let temp = temp_store();
    let (early, late) = (ts("2027-03-01T08:00:00Z"), ts("2027-03-02T08:00:00Z"));
    let half = w.events.len() / 2;
    service(temp.store.clone(), early).receive(w.workpack_id, w.events[..half].to_vec()).unwrap();
    service(temp.store.clone(), late).receive(w.workpack_id, w.events[half..].to_vec()).unwrap();
    let (store, wp) = (&temp.store, w.workpack_id);
    let all = store.events(wp).unwrap();
    let only = |keep: &dyn Fn(&RecordedEvent) -> bool| all.iter().filter(|e| keep(e)).cloned().collect::<Vec<_>>();

    let ids: std::collections::BTreeSet<_> = all.iter().map(|e| e.meta.event_id).collect();
    assert_eq!(store.event_ids(wp).unwrap(), ids);
    for type_name in ["TenderCreated", "SectionVersionPublished", "CriticalFlagSet", "TenderShredRequested"] {
        let expected = only(&|e| e.payload.body.type_name() == type_name);
        assert_eq!(store.events_of_type(wp, type_name).unwrap(), expected, "{type_name}");
    }
    let device = w.device(w.hse_lead);
    let own = only(&|e| e.meta.device_id == device);
    assert!(own.len() > 1);
    assert_eq!(store.events_of_device(wp, device).unwrap(), own);
    for event in &own {
        let next = only(&|e| e.payload.own_prev == Some(event.meta.event_id));
        assert_eq!(store.next_own_events(wp, event.meta.event_id).unwrap(), next);
    }
    assert!(own.iter().any(|e| !store.next_own_events(wp, e.meta.event_id).unwrap().is_empty()), "a chain");
    let since_late: Vec<_> = all[half..].iter().cloned().map(|e| (e, late)).collect();
    assert_eq!(store.held_since(wp, late).unwrap(), since_late);
    assert_eq!(store.held_since(wp, early).unwrap().len(), all.len());
}

#[test]
fn g_38_transferred_decisions_and_outbox_round_trip_deduplicate_and_ignore_shredded() {
    let w = scripted_tender();
    let temp = temp_store();
    let store = &temp.store;
    service(store.clone(), now()).receive(w.workpack_id, w.events.clone()).unwrap();
    let entry = kotev_store::TransferredDecision {
        from_device_id: kotev_testkit::fixtures::id(101),
        suggestion_id: kotev_testkit::fixtures::id(910),
        step_index: 0,
        req_id: kotev_testkit::fixtures::id(911),
        text: text("Rejected clause response"),
        origin: kotev_domain::suggestion::Origin::OwnRecord,
        kind: kotev_store::StepKind::Rejected,
        at: now(),
        by: Some(w.authority),
        reason: Some(text("Outdated scope")),
        lead: None,
    };
    let later = ts("2027-03-02T09:00:00Z");
    assert_eq!(store.imported_decision_trail_count(w.workpack_id, entry.from_device_id).unwrap(), 0);
    assert_eq!(store.last_sent_decision_trail_at(w.workpack_id), Ok(None));
    assert_eq!(
        store.save_transferred_decisions(w.workpack_id, entry.from_device_id, now(), std::slice::from_ref(&entry)),
        Ok(1)
    );
    assert_eq!(store.imported_decision_trail_count(w.workpack_id, entry.from_device_id).unwrap(), 1);
    assert!(store.has_imported_decision_trail(w.workpack_id, entry.from_device_id, now()).unwrap());
    assert!(!store.has_imported_decision_trail(w.workpack_id, entry.from_device_id, later).unwrap());
    assert_eq!(
        store.save_transferred_decisions(w.workpack_id, entry.from_device_id, later, std::slice::from_ref(&entry)),
        Ok(0)
    );
    assert_eq!(store.imported_decision_trail_count(w.workpack_id, entry.from_device_id).unwrap(), 2);
    assert_eq!(store.transferred_decisions(w.workpack_id).unwrap(), vec![entry.clone()]);

    let outbox = kotev_store::PendingDecisionTrail {
        tender_id: w.workpack_id,
        recipient_id: kotev_testkit::fixtures::id(102),
        written_at: later,
        payload: b"sealed-trail".to_vec(),
    };
    let negative = kotev_store::PendingDecisionTrail { written_at: UtcMillis::new(-1).unwrap(), ..outbox.clone() };
    assert_eq!(
        store
            .save_transferred_decisions(w.workpack_id, entry.from_device_id, UtcMillis::new(-1).unwrap(), &[])
            .unwrap_err()
            .kind,
        kotev_app::ports::PortErrorKind::Invalid
    );
    assert_eq!(store.keep_decision_trail_outbox(&negative).unwrap_err().kind, kotev_app::ports::PortErrorKind::Invalid);
    store.keep_decision_trail_outbox(&outbox).unwrap();
    assert_eq!(store.last_sent_decision_trail_at(w.workpack_id), Ok(Some(later)));
    let earlier_outbox = kotev_store::PendingDecisionTrail { written_at: now(), ..outbox.clone() };
    store.keep_decision_trail_outbox(&earlier_outbox).unwrap();
    assert_eq!(store.last_sent_decision_trail_at(w.workpack_id), Ok(Some(later)));
    assert_eq!(
        store.pending_decision_trails(Some(w.workpack_id)).unwrap(),
        vec![earlier_outbox.clone(), outbox.clone()]
    );
    assert_eq!(store.pending_decision_trails(None).unwrap(), vec![earlier_outbox.clone(), outbox.clone()]);
    store.clear_decision_trail_outbox(w.workpack_id, outbox.recipient_id, later).unwrap();
    assert_eq!(store.pending_decision_trails(Some(w.workpack_id)).unwrap(), vec![earlier_outbox]);
    store.clear_decision_trail_outbox(w.workpack_id, outbox.recipient_id, now()).unwrap();
    assert_eq!(store.pending_decision_trails(None).unwrap(), []);
    assert_eq!(store.last_sent_decision_trail_at(w.workpack_id), Ok(Some(later)));
    let missing_wp = kotev_testkit::fixtures::workpack(999);
    assert_eq!(
        store.save_transferred_decisions(missing_wp, entry.from_device_id, now(), std::slice::from_ref(&entry)),
        Ok(0)
    );
    store.keep_decision_trail_outbox(&kotev_store::PendingDecisionTrail { tender_id: missing_wp, ..outbox }).unwrap();
    assert_eq!(store.pending_decision_trails(Some(missing_wp)).unwrap(), []);
    assert_eq!(store.last_sent_decision_trail_at(missing_wp), Ok(None));
}
