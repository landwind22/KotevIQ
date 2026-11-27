//! The event store, the outbox and the commit: replay, atomicity, idempotence, late events.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeMap;

use common::{Rail, count, dump, raw, scripted_tender, service, temp_store};
use kotev_app::ports::{Commit, PortError, PortErrorKind, ReadinessCalculator, WorkPackStore};
use kotev_domain::audit::AuditEntry;
use kotev_domain::event::{
    EventBody, ImportedForPolish, OutcomeRecorded, RecordedEvent, RequirementsExtracted, Superseded,
};
use kotev_domain::readiness::BandThresholds;
use kotev_domain::state::Fold;
use kotev_domain::tender::{DocKind, Outcome, RequirementStatus, Supersession};
use kotev_domain::time::UtcMillis;
use kotev_testkit::fixtures::{evidence, id, sha, text, ts};
use kotev_testkit::{ReqSpec, World};

fn now() -> UtcMillis {
    ts("2027-02-01T12:00:00Z")
}

/// Commits `new` on top of `held`, as the service would after folding both.
fn commit_after(store: &dyn WorkPackStore, world: &World, held: &[RecordedEvent], new: &[RecordedEvent], upload: bool) {
    let fold = Fold::of(&world.roster, held.iter().chain(new));
    let readiness = Rail.compute(&fold.state, BandThresholds::default(), now());
    store
        .commit(Commit {
            workpack_id: world.workpack_id,
            new_events: new,
            upload,
            fold: &fold,
            readiness: &readiness,
            audit: &[],
        })
        .unwrap();
}

#[test]
fn replay_rebuilding_the_read_models_from_events_gives_the_live_state() {
    let world = scripted_tender();
    assert_eq!(world.events.len(), 30);
    let live = temp_store();
    let pc = service(live.store.clone(), &world, now());
    for event in &world.events {
        let report = pc.receive(world.workpack_id, vec![event.clone()]).unwrap();
        assert!(report.rejected.is_empty() && report.pending.is_empty(), "every scripted event applies");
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
    service(other.store.clone(), &world, now()).receive(world.workpack_id, world.events.clone()).unwrap();
    assert_eq!(dump(&raw(&other.path)), live_dump, "a PC that receives the whole log at once agrees");
}

#[test]
fn the_readiness_trend_gets_a_row_only_when_a_section_changes() {
    let world = scripted_tender();
    let t = temp_store();
    let pc = service(t.store.clone(), &world, now());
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
    let pc = service(t.store.clone(), &w, now());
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
    service(other.store.clone(), &w, now()).receive(w.workpack_id, all).unwrap();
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
            EventBody::OutcomeRecorded(OutcomeRecorded { outcome: Outcome::Withdrawn, retention_days: 30 }),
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
    let pc = service(t.store.clone(), &w, now());
    pc.receive(w.workpack_id, w.events.clone()).unwrap();
    pc.receive(w.workpack_id, vec![retire.clone()]).unwrap();
    let conn = raw(&t.path);
    assert_eq!(count(&conn, "SELECT count(*) FROM requirement WHERE superseded = 'withdrawn'"), 1);

    pc.receive(w.workpack_id, vec![withdraw.clone()]).unwrap();
    assert_eq!(count(&conn, "SELECT count(*) FROM requirement WHERE superseded IS NULL AND status = 'met'"), 1);
    assert_eq!(count(&conn, "SELECT count(*) FROM evidence_link"), 1, "the evidence came back with the row");

    let other = temp_store();
    let all: Vec<RecordedEvent> = w.events.iter().cloned().chain([withdraw, retire]).collect();
    service(other.store.clone(), &w, now()).receive(w.workpack_id, all).unwrap();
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
    let readiness = Rail.compute(&fold.state, BandThresholds::default(), now());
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
        audit: &audit,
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
    t.store.mark_uploaded(id(999_999)).unwrap();
    assert_eq!(ids(t.store.outbox(100).unwrap()), local_ids[1..]);
}

#[test]
fn an_event_of_another_work_pack_is_refused() {
    let world = scripted_tender();
    let t = temp_store();
    let mut stray = world.events[0].clone();
    stray.meta.workpack_id = id(77);
    let fold = Fold::default();
    let readiness = Rail.compute(&fold.state, BandThresholds::default(), now());
    let err = t
        .store
        .commit(Commit {
            workpack_id: world.workpack_id,
            new_events: &[stray],
            upload: true,
            fold: &fold,
            readiness: &readiness,
            audit: &[],
        })
        .unwrap_err();
    assert_eq!(err, PortError::new(PortErrorKind::Invalid, "an event belongs to another Work Pack"));
}

#[test]
fn an_id_already_used_by_another_tender_is_refused_not_moved() {
    let world = scripted_tender();
    let t = temp_store();
    commit_after(t.store.as_ref(), &world, &[], &world.events, false);

    // A second Work Pack whose events reuse the first tender's section IDs.
    let mut copy = World::new();
    copy.workpack_id = id(51);
    for _ in 0..5_000 {
        copy.fresh_uuid();
    }
    copy.create_tender();
    let events = copy.events.clone();
    let mut fold = Fold::of(&copy.roster, &events);
    if let Some(tender) = fold.state.tender.as_mut() {
        tender.tender_id = id(72);
    }
    let readiness = Rail.compute(&fold.state, BandThresholds::default(), now());
    let err = t
        .store
        .commit(Commit {
            workpack_id: copy.workpack_id,
            new_events: &events,
            upload: false,
            fold: &fold,
            readiness: &readiness,
            audit: &[],
        })
        .unwrap_err();
    assert_eq!(err, PortError::new(PortErrorKind::Conflict, "insert a read model row"));
    let conn = raw(&t.path);
    assert_eq!(count(&conn, "SELECT count(*) FROM section"), 2, "the first tender keeps its sections");
}
