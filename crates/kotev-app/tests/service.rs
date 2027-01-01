//! The Work Pack use cases, run on simulated PCs wired to in-memory adapters.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use kotev_app::ports::{AuditLog, LocalDocumentArtifacts, OwnHistory as _, ReadinessCalculator, WorkPackStore};
use kotev_app::service::MAX_PAYLOAD_BYTES;
use kotev_app::{AppError, Notice, ReceiveReport};
use kotev_domain::DomainError;
use kotev_domain::audit::verify_chain;
use kotev_domain::event::{
    CriticalFlagSet, DocumentAdded, Draft, EventBody, OutcomeRecorded, RecordedEvent, RequirementOverridden,
    RequirementsExtracted, ShredConfirmed, ShredReason, Superseded, TakeOver, TenderCreated, TenderShredRequested,
};
use kotev_domain::ids::{EventId, KeyId, WorkpackId};
use kotev_domain::readiness::{Band, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{DocKind, Outcome, ReadabilityReport, RequirementStatus, Supersession};
use kotev_domain::time::UtcMillis;
use kotev_readiness::Rail;
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{attestation, evidence, id, key_commitment, sha, text, workpack};
use kotev_testkit::{Pc, ReqSpec, World};

/// One simulated PC per key holder of the scripted organisation. Each owner has marked
/// the sections publishable, as they would before their first publish.
fn pcs(world: &World) -> BTreeMap<KeyId, Pc> {
    [world.authority, world.bid_manager, world.hse_lead, world.finance_lead]
        .into_iter()
        .enumerate()
        .map(|(n, key)| {
            let base = 5_000_000 + 100_000 * u64::try_from(n).unwrap();
            let pc = Pc::new(world.device(key), world.now, base, Arc::new(Rail));
            pc.policy.mark_publishable(world.hse_section);
            pc.policy.mark_publishable(world.finance_section);
            (key, pc)
        })
        .collect()
}

/// Uploads everything in one PC's outbox to every other PC, as a sync round would.
fn sync_from(pcs: &BTreeMap<KeyId, Pc>, sender: KeyId, workpack_id: WorkpackId) {
    let outbox: Vec<RecordedEvent> = pcs[&sender].store.outbox(usize::MAX).unwrap();
    for (key, pc) in pcs {
        if *key != sender {
            pc.service.receive(workpack_id, outbox.clone()).unwrap();
        }
    }
    for event in &outbox {
        pcs[&sender].store.mark_uploaded(event.meta.event_id).unwrap();
    }
}

/// Runs the scripted history through real services: each author's PC executes the command,
/// then syncs. Returns the PCs at the end, and the Work Pack the creating PC opened: the
/// name of its own creation event, whose salt is that PC's.
fn replay(world: &World) -> (BTreeMap<KeyId, Pc>, WorkpackId) {
    let pcs = pcs(world);
    let mut workpack_id = WorkpackId::ZERO;
    for event in &world.events {
        let author = event.payload.author_key_id;
        for pc in pcs.values() {
            pc.clock.set(event.payload.written_at);
        }
        let (service, actor) = (&pcs[&author].service, world.actor(author));
        match event.payload.body.clone() {
            EventBody::TenderCreated(tender) => {
                workpack_id = service.create(&actor, tender, key_commitment(), |_| Ok(())).unwrap();
            }
            body => {
                service.execute(workpack_id, &actor, body).unwrap();
            }
        }
        sync_from(&pcs, author, workpack_id);
    }
    (pcs, workpack_id)
}

/// The world's state as the PCs that replayed it hold it: the same, in their own Work Pack.
fn in_pack(mut state: TenderState, workpack_id: WorkpackId) -> TenderState {
    if let Some(tender) = state.tender.as_mut() {
        tender.tender_id = workpack_id;
    }
    state
}

fn creation(world: &World) -> TenderCreated {
    let EventBody::TenderCreated(tender) = world.events[0].payload.body.clone() else {
        unreachable!("a world starts with its creation event")
    };
    tender
}

fn scripted() -> World {
    let (mut w, reqs) =
        World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section), ReqSpec::weighted(w.finance_section, 1_000)]);
    let met = World::entry(reqs[0], RequirementStatus::Met, vec![evidence(1, None)]);
    w.answer(w.hse_lead, w.hse_section, vec![met]).unwrap();
    w
}

#[test]
fn every_pc_reaches_the_scripted_state_through_execute_and_receive() {
    let world = scripted();
    let (pcs, wp) = replay(&world);
    for pc in pcs.values() {
        let fold = pc.service.view(wp).unwrap();
        assert_eq!(fold.state, in_pack(world.state(), wp));
        assert!(fold.rejected().next().is_none() && fold.waiting.is_empty());
        assert!(pc.store.outbox(usize::MAX).unwrap().is_empty(), "everything written was uploaded");
    }
}

#[test]
fn a_command_commits_its_event_outbox_row_read_model_and_audit_entry_together() {
    let world = scripted();
    let pcs = pcs(&world);
    let bid_manager = &pcs[&world.bid_manager];
    let wp = bid_manager
        .service
        .create(&world.actor(world.bid_manager), creation(&world), key_commitment(), |_| Ok(()))
        .unwrap();

    let stored = bid_manager.store.events(wp).unwrap();
    assert_eq!(stored.len(), 1);
    let event_id = stored[0].meta.event_id;
    assert_eq!(bid_manager.store.outbox(10).unwrap(), stored);
    let (state, _) = bid_manager.store.read_model(wp).unwrap();
    assert_eq!(state.tender.map(|t| t.tender_id), Some(wp), "the tender's ID is its Work Pack's");

    let audit = bid_manager.store.records().unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].entry.event_type.as_str(), "TenderCreated");
    assert_eq!(audit[0].entry.object_id, Some(event_id.to_string()));
    assert_eq!(audit[0].entry.actor_key_id, world.bid_manager);
}

#[test]
fn a_refused_command_writes_nothing() {
    let world = scripted();
    let pcs = pcs(&world);
    let lead = &pcs[&world.hse_lead];
    let orphan = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    let refused = lead.service.execute(world.workpack_id, &world.actor(world.hse_lead), orphan);

    assert_eq!(refused, Err(AppError::Domain(DomainError::NoTender)));
    assert_eq!(lead.store.events(world.workpack_id).unwrap(), [] as [kotev_domain::event::RecordedEvent; 0]);
    assert_eq!(lead.store.outbox(10).unwrap(), [] as [kotev_domain::event::RecordedEvent; 0]);
    assert_eq!(lead.store.records().unwrap(), [] as [kotev_domain::audit::AuditRecord; 0]);
    assert!(lead.store.read_model(world.workpack_id).is_none());
}

/// Evidence runs out at midnight. The event carries the time that the condition was asked for, however long that takes.
#[test]
fn fr_95_a_condition_holds_for_the_state_and_the_time_of_the_event_or_nothing_is_written() {
    let world = scripted();
    let (pcs, wp) = replay(&world);
    let (pc, actor) = (&pcs[&world.authority], world.actor(world.authority));
    let flag = |critical| EventBody::CriticalFlagSet(CriticalFlagSet { critical });
    let held = pc.store.events(wp).unwrap();

    let refused = pc.service.execute_when(wp, &actor, flag(true), &|_, _| false);
    assert_eq!(refused, Err(AppError::NoLongerStands));
    assert_eq!(pc.store.events(wp).unwrap(), held);

    let asked = Mutex::new(None);
    let written = pc.service.execute_when(wp, &actor, flag(true), &|state, at| {
        pc.clock.advance_ms(86_400_000);
        *asked.lock().unwrap() = Some(at);
        state.tender.is_some()
    });
    let events = pc.store.events(wp).unwrap();
    let event = events.iter().find(|event| Ok(event.meta.event_id) == written).unwrap();
    assert_eq!(Some(event.payload.written_at), *asked.lock().unwrap());
}

/// An event that no envelope can hold would stand at the head of the queue for ever, and no later one would leave.
#[test]
fn an_event_that_could_never_be_sent_is_refused_and_not_written() {
    let world = scripted();
    let (pcs, wp) = replay(&world);
    let (pc, actor) = (&pcs[&world.authority], world.actor(world.authority));
    let held = pc.store.events(wp).unwrap();
    let req_id = *world.fold().state.requirements.keys().next().unwrap();
    let set = |reason: &str| {
        let reason = text(reason);
        EventBody::RequirementOverridden(RequirementOverridden { req_id, status: RequirementStatus::Met, reason })
    };
    let refused = pc.service.execute(wp, &actor, set(&"x".repeat(MAX_PAYLOAD_BYTES)));
    assert_eq!(refused, Err(AppError::TooLargeToSend));
    assert_eq!(pc.store.events(wp).unwrap(), held);
    pc.service.execute(wp, &actor, set("The registrar confirmed it")).unwrap();
}

#[test]
fn a_failed_commit_leaves_nothing_behind_and_the_retry_succeeds() {
    let world = scripted();
    let pcs = pcs(&world);
    let bid_manager = &pcs[&world.bid_manager];
    let actor = world.actor(world.bid_manager);

    bid_manager.store.fail_next_commit();
    let mut opened = None;
    let failed = bid_manager.service.create(&actor, creation(&world), key_commitment(), |wp| {
        opened = Some(wp);
        Ok(())
    });
    assert!(matches!(failed, Err(AppError::Port(_))));
    let wp = opened.unwrap();
    assert_eq!(bid_manager.store.events(wp).unwrap(), [] as [kotev_domain::event::RecordedEvent; 0]);
    assert_eq!(bid_manager.store.records().unwrap(), [] as [kotev_domain::audit::AuditRecord; 0]);

    let retried = bid_manager.service.create(&actor, creation(&world), key_commitment(), |_| Ok(())).unwrap();
    assert_eq!(bid_manager.store.events(retried).unwrap().len(), 1);
}

#[test]
fn fr_06_a_document_and_its_requirements_are_stored_together_or_not_at_all() {
    let mut world = scripted();
    let (pcs, wp) = replay(&world);
    let (pc, actor) = (&pcs[&world.bid_manager], world.actor(world.bid_manager));
    let document = |n: u8| DocumentAdded {
        doc_id: id(700 + u64::from(n)),
        file_name: text("Annex.pdf"),
        sha256: sha(n),
        pages: Some(1),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    };
    let requirement = world.new_requirement(ReqSpec::pass_fail(world.hse_section));
    let read = |doc: &DocumentAdded, replaced| RequirementsExtracted {
        doc_id: doc.doc_id,
        requirements: vec![requirement.clone()],
        superseded: replaced,
    };
    let addendum = |n: u8| DocumentAdded { kind: DocKind::Addendum { addendum_no: u32::from(n) }, ..document(n) };
    let withdraw = |doc: &DocumentAdded, req_id| RequirementsExtracted {
        doc_id: doc.doc_id,
        requirements: Vec::new(),
        superseded: vec![Superseded { req_id, by: Supersession::Withdrawn }],
    };
    let count = || (pc.store.events(wp).unwrap().len(), pc.store.records().unwrap().len());
    let (state, _) = pc.store.read_model(wp).unwrap();
    let gone = state.requirements.values().find(|req| req.is_live()).unwrap().req_id;
    let none_artifacts = LocalDocumentArtifacts::default();
    pc.service.add_document(wp, &actor, addendum(73), withdraw(&addendum(73), gone), &none_artifacts).unwrap();
    let before = count();

    // A clause that no longer counts refuses the requirements, and the document with them.
    let refused = pc.service.add_document(wp, &actor, addendum(74), withdraw(&addendum(74), gone), &none_artifacts);
    assert_eq!(refused.unwrap_err(), AppError::Domain(DomainError::Superseded));
    assert_eq!(count(), before);
    pc.store.fail_next_commit();
    let failed = pc.service.add_document(wp, &actor, document(71), read(&document(71), Vec::new()), &none_artifacts);
    assert!(matches!(failed, Err(AppError::Port(_))), "{failed:?}");
    assert_eq!(count(), before);

    pc.service.add_document(wp, &actor, document(71), read(&document(71), Vec::new()), &none_artifacts).unwrap();
    assert_eq!(count(), (before.0 + 2, before.1 + 2), "two events, each with its audit entry");
    let (state, _) = pc.store.read_model(wp).unwrap();
    assert!(state.documents.contains_key(&document(71).doc_id) && state.requirements.contains_key(&requirement.req_id));
    // A cover letter holds no requirement, and that needs no second event.
    let none = RequirementsExtracted { requirements: Vec::new(), ..read(&document(72), Vec::new()) };
    pc.service.add_document(wp, &actor, document(72), none, &none_artifacts).unwrap();
    assert_eq!(count(), (before.0 + 3, before.1 + 3));
}

#[test]
fn fr_86_nothing_is_published_from_a_section_marked_private() {
    let mut world = scripted();
    let (pcs, wp) = replay(&world);
    let lead = &pcs[&world.hse_lead];
    let before = lead.store.events(wp).unwrap().len();

    lead.policy.mark_private(world.hse_section);
    let version = EventBody::SectionVersionPublished(world.version_body(world.hse_section));
    let actor = world.actor(world.hse_lead);
    assert_eq!(lead.service.execute(wp, &actor, version.clone()), Err(AppError::SectionPrivate));
    assert_eq!(lead.store.events(wp).unwrap().len(), before);
    assert!(lead.store.outbox(10).unwrap().is_empty(), "private work never reaches the outbox");

    lead.policy.mark_publishable(world.hse_section);
    let version_id = match &version {
        EventBody::SectionVersionPublished(v) => v.version_id,
        _ => panic!("expected section version"),
    };
    lead.service.execute(wp, &actor, version).unwrap();
    assert_eq!(lead.store.outbox(10).unwrap().len(), 1);

    lead.policy.mark_private(world.hse_section);
    let manifest = EventBody::ManifestPublished(kotev_domain::event::ManifestPublished { version_id, entries: vec![] });
    assert_eq!(lead.service.execute(wp, &actor, manifest), Err(AppError::SectionPrivate));
    assert_eq!(lead.store.outbox(10).unwrap().len(), 1);
}

#[test]
fn receiving_the_same_events_twice_changes_nothing() {
    let world = scripted();
    let pcs = pcs(&world);
    let authority = &pcs[&world.authority];

    let first = authority.service.receive(world.workpack_id, world.events.clone()).unwrap();
    assert_eq!(first.stored.len(), world.events.len());
    let snapshot = authority.store.read_model(world.workpack_id);

    let mut notices = authority.bus.subscribe();
    let again = authority.service.receive(world.workpack_id, world.events.clone()).unwrap();
    assert_eq!(again.stored, [] as [kotev_domain::ids::EventId; 0]);
    assert_eq!(authority.store.events(world.workpack_id).unwrap().len(), world.events.len());
    assert_eq!(authority.store.read_model(world.workpack_id), snapshot);
    assert!(notices.try_recv().is_err(), "a duplicate delivery raises no notice");
    assert!(authority.store.outbox(10).unwrap().is_empty(), "received events are never re-uploaded");
}

#[test]
fn events_arriving_in_any_order_give_the_same_read_model() {
    let world = scripted();
    let in_order = pcs(&world);
    let reversed = pcs(&world);
    in_order[&world.authority].service.receive(world.workpack_id, world.events.clone()).unwrap();
    for event in world.events.iter().rev() {
        reversed[&world.authority].service.receive(world.workpack_id, vec![event.clone()]).unwrap();
    }
    let a = in_order[&world.authority].store.read_model(world.workpack_id).unwrap();
    let b = reversed[&world.authority].store.read_model(world.workpack_id).unwrap();
    assert_eq!(a.0, b.0);
    assert_eq!(a.0, world.state());
}

#[test]
fn replaying_the_events_rebuilds_the_same_read_models() {
    let world = scripted();
    let (pcs, wp) = replay(&world);
    let authority = &pcs[&world.authority];
    let live = authority.store.read_model(wp).unwrap();

    authority.store.drop_read_models();
    assert!(authority.store.read_model(wp).is_none());
    authority.service.rebuild(wp).unwrap();

    assert_eq!(authority.store.read_model(wp).unwrap(), live);
}

#[test]
fn e_01_a_band_or_gate_change_raises_a_readiness_notice() {
    let (mut world, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let (pcs, wp) = replay(&world);
    let lead = &pcs[&world.hse_lead];
    let mut notices = lead.bus.subscribe();

    let version = world.publish(world.hse_lead, world.hse_section);
    let met = World::entry(reqs[0], RequirementStatus::Met, vec![evidence(1, None)]);
    let manifest = kotev_domain::event::ManifestPublished { version_id: version, entries: vec![met] };
    let actor = world.actor(world.hse_lead);
    let publish = world.events.last().unwrap().payload.body.clone();
    lead.service.execute(wp, &actor, publish).unwrap();
    lead.service.execute(wp, &actor, EventBody::ManifestPublished(manifest)).unwrap();

    let mut seen = Vec::new();
    while let Ok(notice) = notices.try_recv() {
        seen.push(notice);
    }
    let changes: Vec<_> = seen.iter().filter(|n| matches!(n, Notice::ReadinessChanged { .. })).collect();
    assert_eq!(changes, [&Notice::ReadinessChanged { workpack_id: wp, band: Some(Band::Go), blocked: false }]);
    assert_eq!(seen.iter().filter(|n| matches!(n, Notice::EventsCommitted { local: true, .. })).count(), 2);
}

/// The rail, which first runs what a test gave it. A write asks for the score after it read the events and before it
/// commits.
#[derive(Default)]
struct Between(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl ReadinessCalculator for Between {
    fn compute(&self, state: &TenderState, at: UtcMillis) -> TenderReadiness {
        let run = self.0.lock().unwrap().take();
        if let Some(run) = run {
            run();
        }
        Rail.compute(state, at)
    }
}

/// A sync that comes while the person writes waits for the commit. If it did not, the read models would lack what it
/// brought until the next write.
#[test]
fn a_sync_between_the_read_and_the_commit_of_a_write_is_in_the_read_models() {
    let (mut world, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let wp = world.events[0].meta.workpack_id;
    let between = Arc::new(Between::default());
    let pc = Pc::new(world.device(world.authority), world.now, 5_000_000, between.clone());
    pc.service.receive(wp, world.events.clone()).unwrap();
    pc.own_history.mark_pulled(wp).unwrap();
    let held = world.events.len();
    let not_met = World::entry(reqs[0], RequirementStatus::NotMet, vec![]);
    world.answer(world.hse_lead, world.hse_section, vec![not_met]).unwrap();
    let synced = world.events[held..].to_vec();

    let (send, done) = mpsc::channel();
    let service = pc.service.clone();
    let (tell, early) = mpsc::channel();
    *between.0.lock().unwrap() = Some(Box::new(move || {
        std::thread::spawn(move || {
            let stored = service.receive(wp, synced).map(|report| report.stored.len()).unwrap();
            // Nobody listens any more once the write has gone on.
            let _ = tell.send(());
            send.send(stored).unwrap();
        });
        // A sync that does not wait for the write ends here, long before the time is up.
        let waited = early.recv_timeout(Duration::from_secs(2));
        assert_eq!(waited, Err(mpsc::RecvTimeoutError::Timeout), "the sync committed in the middle of a write");
    }));
    let critical = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    pc.service.execute(wp, &world.actor(world.authority), critical).unwrap();
    assert_eq!(done.recv_timeout(Duration::from_secs(20)).unwrap(), 2);

    let (state, _) = pc.store.read_model(wp).unwrap();
    assert_eq!(state, pc.service.view(wp).unwrap().state);
    assert_eq!(state.requirements[&reqs[0]].status, RequirementStatus::NotMet);
    assert!(state.tender.unwrap().critical);
}

fn at(millis: i64) -> UtcMillis {
    UtcMillis::new(millis).unwrap()
}

/// No event is held back for its clock: one written a year ahead, or at the last instant there
/// is, is stored and folded, its time bounded by the spine, and writing goes on.
#[test]
fn no_synced_event_is_held_for_its_clock_and_writing_goes_on() {
    let mut world = scripted();
    let pcs = pcs(&world);
    let hse = &pcs[&world.hse_lead];
    hse.service.receive(world.workpack_id, world.events.clone()).unwrap();
    let last_instant = kotev_testkit::fixtures::ts("9000-01-01T00:00:00Z").get();
    for (far, fingerprint) in [(world.now.get() + 365 * 86_400_000, 201), (last_instant, 202)] {
        world.now = at(far);
        let body = document(&mut world, fingerprint);
        let ahead = world.draft(world.finance_lead, body).unwrap();
        world.events.push(ahead.clone());
        let report = hse.service.receive(world.workpack_id, vec![ahead.clone()]).unwrap();
        assert_eq!(report, ReceiveReport { stored: vec![ahead.meta.event_id], ..ReceiveReport::default() });
        let flag = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
        assert!(
            hse.service.execute(world.workpack_id, &world.actor(world.hse_lead), flag).is_err(),
            "a lead's Authority act is refused, not blocked"
        );
        let body = document(&mut world, fingerprint + 10);
        let written = hse.service.execute(world.workpack_id, &world.actor(world.hse_lead), body);
        assert!(written.is_ok(), "{written:?}");
    }
}

#[test]
fn a_synced_event_that_breaks_a_rule_is_stored_reported_and_not_applied() {
    let mut world = scripted();
    let pcs = pcs(&world);
    let authority = &pcs[&world.authority];
    authority.service.receive(world.workpack_id, world.events.clone()).unwrap();
    let mut notices = authority.bus.subscribe();

    // A department lead's modified client writes an Authority act, which its own PC would refuse.
    let heads: Vec<EventId> = world.fold().heads.into_iter().collect();
    let forged = world.forge(
        world.actor(world.hse_lead),
        None,
        heads,
        EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }),
    );
    let report = authority.service.receive(world.workpack_id, vec![forged.clone()]).unwrap();

    assert_eq!(report.stored, [forged.meta.event_id]);
    assert_eq!(report.rejected.iter().map(|r| r.reason.clone()).collect::<Vec<_>>(), [DomainError::NotAllowed]);
    assert!(!authority.service.view(world.workpack_id).unwrap().state.tender.unwrap().critical);
    let rejected = Notice::EventsRejected { workpack_id: world.workpack_id, event_ids: vec![forged.meta.event_id] };
    assert!(std::iter::from_fn(|| notices.try_recv().ok()).any(|n| n == rejected));
}

#[test]
fn events_addressed_to_another_work_pack_are_ignored() {
    let world = scripted();
    let pcs = pcs(&world);
    let authority = &pcs[&world.authority];
    let report = authority.service.receive(workpack(999), world.events.clone()).unwrap();
    assert_eq!(report.stored, [] as [kotev_domain::ids::EventId; 0]);
    assert_eq!(authority.store.events(workpack(999)).unwrap(), [] as [kotev_domain::event::RecordedEvent; 0]);
}

#[test]
fn c_14_the_audit_log_of_a_whole_bid_verifies_and_names_each_action() {
    let world = scripted();
    let (pcs, _) = replay(&world);
    let lead_log = pcs[&world.hse_lead].store.records().unwrap();
    assert_eq!(verify_chain(&lead_log, FakeDigest::hash), Ok(()));
    let types: Vec<_> = lead_log.iter().map(|r| r.entry.event_type.as_str()).collect();
    assert_eq!(types, ["SectionVersionPublished", "ManifestPublished"], "a PC audits what its own key holder did");

    let mut tampered = lead_log;
    tampered[0].entry.object_id = Some("something else".into());
    assert!(verify_chain(&tampered, FakeDigest::hash).is_err());
}

#[test]
fn a_synced_event_whose_parents_have_not_arrived_waits_as_pending() {
    let world = scripted();
    let pcs = pcs(&world);
    let authority = &pcs[&world.authority];
    let (last, earlier) = world.events.split_last().unwrap();

    let early = authority.service.receive(world.workpack_id, vec![last.clone()]).unwrap();
    assert_eq!(early.waiting, [last.meta.event_id]);
    assert_eq!(authority.service.view(world.workpack_id).unwrap().state.tender, None);

    let rest = authority.service.receive(world.workpack_id, earlier.to_vec()).unwrap();
    assert_eq!(rest.waiting, []);
    assert_eq!(authority.service.view(world.workpack_id).unwrap().state, world.state());
}

#[test]
fn fr_86_a_section_is_private_until_its_owner_marks_it_publishable() {
    let (mut world, _) = World::open_tender(|_| vec![]);
    let lead = Pc::new(world.device(world.hse_lead), world.now, 9_000_000, Arc::new(Rail));
    lead.service.receive(world.workpack_id, world.events.clone()).unwrap();

    let version = EventBody::SectionVersionPublished(world.version_body(world.hse_section));
    let refused = lead.service.execute(world.workpack_id, &world.actor(world.hse_lead), version);
    assert_eq!(refused, Err(AppError::SectionPrivate));
    assert_eq!(lead.store.outbox(10).unwrap(), []);
}

fn document(w: &mut World, fingerprint: u8) -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: w.fresh(),
        file_name: text("Addendum 1.pdf"),
        sha256: sha(fingerprint),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

/// F3 at the service (independent review). A key holder's modified client signs two payloads
/// under one envelope header, meant to stand under one event ID. A name is the hash of the
/// payload, so they are two events: whatever order two PCs are offered them in, both PCs hold
/// both and fold one state.
#[test]
fn f3_two_payloads_under_one_header_are_two_events_and_every_pc_agrees() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let insider = w.actor(w.finance_lead);
    let parents: Vec<_> = w.fold().heads.into_iter().collect();
    let body = document(&mut w, 201);
    let first = w.forge(insider, None, parents, body);
    let other = document(&mut w, 202);
    let mut payload = first.payload.clone();
    payload.body = other;
    let second = w.name(Draft {
        workpack_id: first.meta.workpack_id,
        key_epoch: first.meta.key_epoch,
        device_id: first.meta.device_id,
        payload,
    });
    assert_eq!((first.meta.workpack_id, first.meta.device_id), (second.meta.workpack_id, second.meta.device_id));
    assert_ne!(first.meta.event_id, second.meta.event_id, "one header, two payloads, two names");

    let base = 5_000_000;
    let pc = |n: u64| Pc::new(id(900 + n), w.now, base + 100_000 * n, Arc::new(Rail));
    let (pc_1, pc_2) = (pc(1), pc(2));
    for (pc, order) in [(&pc_1, [&first, &second]), (&pc_2, [&second, &first])] {
        pc.clock.set(UtcMillis::new(w.now.get() + 86_400_000).unwrap());
        pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
        for event in order {
            pc.service.receive(w.workpack_id, vec![event.clone()]).unwrap();
        }
    }
    let held = |pc: &Pc| {
        let mut events = pc.store.events(w.workpack_id).unwrap();
        events.sort_by_key(|e| e.meta.event_id);
        events
    };
    assert_eq!(held(&pc_1), held(&pc_2), "both PCs hold the same events");
    assert_eq!(pc_1.service.view(w.workpack_id).unwrap(), pc_2.service.view(w.workpack_id).unwrap());
}

/// F7, the creation half (independent review). The creating PC signs a second creation event
/// that makes it the owner of every section, then an ordinary event that names the copy as a
/// parent, so that an honest PC builds on it. A creation event's name is its Work Pack, so the
/// copy belongs to another Work Pack: this one never takes it, the link waits for a parent it
/// will never hold, and the tender the team built on stands.
#[test]
fn f7_a_second_creation_event_opens_another_work_pack_and_cannot_take_over_the_tender() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let hse_version = w.publish(w.hse_lead, w.hse_section);
    let creator = w.actor(w.bid_manager);
    let mut hijack = w.events[0].payload.body.clone();
    if let EventBody::TenderCreated(created) = &mut hijack {
        created.title = text("Hijacked");
        created.sections.iter_mut().for_each(|s| s.owner_key_id = creator.key_id);
    }
    let copy = w.forge(creator, None, [], hijack);
    assert_ne!(copy.meta.workpack_id, w.workpack_id, "a second creation event names a Work Pack of its own");

    let mut parents: Vec<_> = w.fold().heads.into_iter().collect();
    parents.push(copy.meta.event_id);
    let own = w.events.iter().rev().find(|e| e.meta.device_id == creator.device_id).map(|e| e.meta.event_id);
    let body = document(&mut w, 210);
    let link = w.forge(creator, own, parents, body);

    let authority = Pc::new(w.device(w.authority), w.now, 6_000_000, Arc::new(Rail));
    authority.clock.set(UtcMillis::new(w.now.get() + 86_400_000).unwrap());
    authority.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let report = authority.service.receive(w.workpack_id, vec![copy.clone(), link.clone()]).unwrap();
    assert_eq!(report.stored, [link.meta.event_id], "the copy is not an event of this Work Pack");
    assert_eq!(report.waiting, [link.meta.event_id], "the link waits for a parent this Work Pack never holds");
    let flagged = authority
        .service
        .execute(w.workpack_id, &w.actor(w.authority), EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }))
        .unwrap();

    let after = authority.service.view(w.workpack_id).unwrap();
    assert!(after.applied().any(|e| e == flagged));
    let tender = after.state.tender.as_ref().unwrap();
    assert_eq!(tender.title.as_str(), "Gas Pipeline EPC, Lot 2", "the creation event the team built on stands");
    assert_eq!(after.state.sections[&w.hse_section].owner_key_id, w.hse_lead, "the HSE lead owns the HSE section");
    assert!(after.state.sections[&w.hse_section].versions.iter().any(|v| v.version_id == hse_version));
}

fn outcome() -> EventBody {
    EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 })
}

/// F4 at the service, on the new shape. The thief of the lost sequencer PC withdraws and asks
/// for an early shred. The successor's PC takes over with the recovery key, keeping only what
/// the lost PC wrote before the theft. A PC that stores the thief's events one pull before the
/// take-over and a PC that takes everything at once hold the same set, and so the same tender:
/// the early request is not attested, so neither purges.
#[test]
fn f4_a_pc_that_stores_the_thiefs_shred_one_pull_before_the_take_over_keeps_the_tender_as_every_pc_does() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let lost = w.actor(w.authority);
    let keep = w.events.iter().rev().find(|e| e.meta.device_id == lost.device_id).map(|e| e.meta.event_id);
    let before_the_theft = w.events.clone();
    let withdraw = w.draft(w.authority, outcome()).unwrap();
    w.events.push(withdraw.clone());
    let shred = w
        .draft(
            w.authority,
            EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested }),
        )
        .unwrap();
    w.events.truncate(before_the_theft.len());
    w.replace_device(w.authority, id(199));
    let take_over = w.take_over(w.authority, lost.device_id, keep);
    let take_over = w.events.iter().find(|e| e.meta.event_id == take_over).unwrap().clone();

    let pc = |n: u64| {
        let pc = Pc::new(id(900 + n), w.now, 5_000_000 + 100_000 * n, Arc::new(Rail));
        pc.clock.set(UtcMillis::new(w.now.get() + 86_400_000).unwrap());
        pc
    };
    let (together, one_pull_early) = (pc(1), pc(2));
    let mut all = before_the_theft.clone();
    all.extend([withdraw.clone(), shred.clone(), take_over.clone()]);
    together.service.receive(w.workpack_id, all).unwrap();
    let mut early = before_the_theft;
    early.extend([withdraw.clone(), shred]);
    one_pull_early.service.receive(w.workpack_id, early).unwrap();
    assert_eq!(
        one_pull_early.store.shredded(w.workpack_id).unwrap(),
        None,
        "an unattested early request is never final"
    );
    one_pull_early.service.receive(w.workpack_id, vec![take_over]).unwrap();

    for pc in [&together, &one_pull_early] {
        assert_eq!(pc.store.shredded(w.workpack_id).unwrap(), None);
        let fold = pc.service.view(w.workpack_id).unwrap();
        assert!(fold.removed.contains(&withdraw.meta.event_id), "the thief's close is removed");
        assert_eq!(fold.sequencer, Some(id(199)));
    }
    assert_eq!(together.service.view(w.workpack_id).unwrap(), one_pull_early.service.view(w.workpack_id).unwrap());
    assert_eq!(together.store.read_model(w.workpack_id), one_pull_early.store.read_model(w.workpack_id));
}

/// Invariant 1 at the service: however a shredding set is split into pulls, every PC ends with
/// the same tombstone, and a PC missing only the confirmation keeps the tender until it arrives.
#[test]
fn every_split_of_a_shredding_set_into_pulls_ends_in_the_same_tombstone() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    w.write(w.authority, outcome());
    w.now = w.state().tender.unwrap().retention_until.unwrap();
    let request = w.write(
        w.authority,
        EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::RetentionReached }),
    );
    w.write(w.bid_manager, EventBody::ShredConfirmed(ShredConfirmed { request }));
    assert!(w.fold().shredded.is_some());

    let pc = |n: u64| Pc::new(id(900 + n), w.now, 5_000_000 + 100_000 * n, Arc::new(Rail));
    let (whole, one_by_one, late) = (pc(1), pc(2), pc(3));
    whole.service.receive(w.workpack_id, w.events.clone()).unwrap();
    for event in w.events.iter().rev() {
        one_by_one.service.receive(w.workpack_id, vec![event.clone()]).unwrap();
    }
    let (confirmation, rest) = w.events.split_last().unwrap();
    late.service.receive(w.workpack_id, rest.to_vec()).unwrap();
    assert_eq!(late.store.shredded(w.workpack_id).unwrap(), None, "a request alone purges nothing");
    assert!(late.store.read_model(w.workpack_id).is_some());
    late.service.receive(w.workpack_id, vec![confirmation.clone()]).unwrap();

    let tombstone = whole.store.shredded(w.workpack_id).unwrap();
    assert!(tombstone.is_some());
    for pc in [&one_by_one, &late] {
        assert_eq!(pc.store.shredded(w.workpack_id).unwrap(), tombstone);
        assert_eq!(pc.store.events(w.workpack_id).unwrap(), [] as [RecordedEvent; 0]);
        assert!(pc.store.read_model(w.workpack_id).is_none());
    }
}

/// A tender and one attested event on top: a take-over from the lost sequencer PC, or, on
/// a withdrawn tender, an early shred request (FR-88).
fn with_an_attested_event(take_over: bool) -> (World, Vec<RecordedEvent>, RecordedEvent) {
    let (mut w, _) = World::open_tender(|_| vec![]);
    if take_over {
        let lost = w.actor(w.authority);
        w.replace_device(w.authority, id(199));
        let base = w.events.clone();
        w.take_over(w.authority, lost.device_id, None);
        let event = w.events.last().unwrap().clone();
        return (w, base, event);
    }
    w.write(w.authority, outcome());
    let base = w.events.clone();
    w.write_attested(
        w.authority,
        EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested }),
    );
    let event = w.events.last().unwrap().clone();
    (w, base, event)
}

/// Finding 3 of the second review: one name, two copies, only one of them attested by the
/// recovery key. Whichever copy a PC receives first, it ends with the attested one and the
/// fold it gives: the same sequencer, and the same purge.
#[test]
fn an_attested_copy_counts_whichever_copy_of_its_name_arrived_first() {
    for take_over in [true, false] {
        let (w, base, attested) = with_an_attested_event(take_over);
        let plain = RecordedEvent { attestation: None, ..attested.clone() };
        let pc = |n: u64| Pc::new(id(900 + n), w.now, 5_000_000 + 100_000 * n, Arc::new(Rail));
        let (plain_first, attested_first) = (pc(1), pc(2));
        plain_first.service.receive(w.workpack_id, base.iter().cloned().chain([plain.clone()]).collect()).unwrap();
        let report = plain_first.service.receive(w.workpack_id, vec![attested.clone()]).unwrap();
        assert_eq!(report.stored, vec![attested.meta.event_id], "the attestation is news");
        attested_first
            .service
            .receive(w.workpack_id, base.iter().cloned().chain([attested.clone()]).collect())
            .unwrap();
        assert_eq!(attested_first.service.receive(w.workpack_id, vec![plain]).unwrap(), ReceiveReport::default());
        for pc in [&plain_first, &attested_first] {
            if take_over {
                assert_eq!(pc.service.view(w.workpack_id).unwrap().sequencer, Some(id(199)));
                let held = pc.store.events(w.workpack_id).unwrap();
                assert!(held.iter().any(|e| e.meta.event_id == attested.meta.event_id && e.attested()));
            } else {
                assert!(pc.store.shredded(w.workpack_id).unwrap().is_some(), "the attested early request purges");
            }
        }
    }
}

#[path = "../../kotev-domain/tests/common/mod.rs"]
mod mini;

/// Finding 9 of the second review, admitted in the design's section 16: the tombstone keeps
/// the time of the smallest-named request final in the set a PC purged on. With two final
/// retention requests, a PC that purged before the second arrived keeps the first one's time,
/// and a PC that got both keeps the smaller name's. Both purge.
#[test]
fn with_two_final_requests_the_tombstone_time_is_that_of_the_request_the_pc_purged_on() {
    use mini::{Mini, confirm, shred};
    let mut w = Mini::new();
    let (a1, bm, lead) = (
        w.dev(kotev_domain::org::Role::Authority),
        w.dev(kotev_domain::org::Role::BidManager),
        w.dev(kotev_domain::org::Role::DepartmentLead),
    );
    let c = w.create(&bm, &a1, (&lead, &lead));
    let o = w.draft(&a1, &[c].into(), mini::outcome(), 1).unwrap();
    let r1 = w.draft(&a1, &[c, o].into(), shred(ShredReason::RetentionReached), 60).unwrap();
    let k1 = w.draft(&bm, &[c, o, r1].into(), confirm(r1), 61).unwrap();
    let mut t = 70;
    let mut r2 = w.draft(&a1, &[c, o, r1].into(), shred(ShredReason::RetentionReached), t).unwrap();
    while r2 > r1 {
        w.events.remove(&r2);
        t += 1;
        r2 = w.draft(&a1, &[c, o, r1].into(), shred(ShredReason::RetentionReached), t).unwrap();
    }
    let k2 = w.draft(&bm, &[c, o, r1, r2].into(), confirm(r2), t + 1).unwrap();
    let events = |names: &[EventId]| names.iter().map(|n| w.event(*n).clone()).collect::<Vec<_>>();
    let pc = |n: u64| Pc::new(id(9_000 + n), Mini::at(0), 7_000_000 + n * 100_000, Arc::new(Rail));
    let (first, whole) = (pc(1), pc(2));
    first.service.receive(w.workpack_id(), events(&[c, o, r1, k1])).unwrap();
    first.service.receive(w.workpack_id(), events(&[r2, k2])).unwrap();
    whole.service.receive(w.workpack_id(), events(&[c, o, r1, k1, r2, k2])).unwrap();
    let at = |pc: &Pc| pc.store.shredded(w.workpack_id()).unwrap().map(|tomb| tomb.shredded_at);
    assert_eq!(at(&first), Some(Mini::at(60)), "the first PC purged on r1 alone");
    assert_eq!(at(&whole), Some(Mini::at(t)), "the other on the set, whose smallest final request is r2");
}

const DAY_MS: i64 = 86_400_000;

fn days_after(at: UtcMillis, days: i64) -> UtcMillis {
    UtcMillis::new(at.get() + days * DAY_MS).unwrap()
}

fn retention_request() -> EventBody {
    EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::RetentionReached })
}

/// Section 9's software rule: a PC confirms a retention shred request only once its own clock
/// is past retention counted from the moment it first held the close, and past the close's own
/// retention date; never a request its own PC or key wrote; and once.
#[test]
fn a_retention_confirmation_counts_retention_from_when_this_pc_first_held_the_close() {
    // This PC's own policy keeps closed tenders 10 days, the same as the close says.
    let (mut w, _) = World::open_tender(|_| vec![]);
    w.write(
        w.authority,
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 10 }),
    );
    w.now = w.state().tender.unwrap().retention_until.unwrap();
    w.write(w.authority, retention_request());
    let held = days_after(w.now, 5);
    let bm = Pc::new(w.device(w.bid_manager), held, 7_000_000, Arc::new(Rail));
    bm.policy.policy.lock().unwrap().retention_days_after_close = 10;
    bm.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let actor = w.actor(w.bid_manager);

    let not_yet = Err(AppError::Domain(DomainError::RetentionNotReached));
    assert_eq!(bm.service.confirm_retention_shred(w.workpack_id, &actor), not_yet, "five days held");
    bm.clock.set(UtcMillis::new(days_after(held, 10).get() - 1).unwrap());
    assert_eq!(bm.service.confirm_retention_shred(w.workpack_id, &actor), not_yet, "a millisecond short");
    bm.clock.set(days_after(held, 10));
    let confirmed = bm.service.confirm_retention_shred(w.workpack_id, &actor).unwrap();
    assert_eq!(bm.service.confirm_retention_shred(w.workpack_id, &actor), Ok(confirmed), "and only once");
    assert_eq!(bm.store.outbox(usize::MAX).unwrap().len(), 1);

    let authority = Pc::new(w.device(w.authority), days_after(held, 100), 7_100_000, Arc::new(Rail));
    authority.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let own = authority.service.confirm_retention_shred(w.workpack_id, &w.actor(w.authority));
    assert_eq!(own, Err(AppError::Domain(DomainError::NotAllowed)), "not the request this PC wrote");
}

/// ADR-0044: the fold counts a retention confirmation only from the PC that wrote the tender's
/// creation, so no other PC writes one, however long it has held the close.
#[test]
fn s1_only_the_pc_that_created_the_tender_writes_a_retention_confirmation() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    w.write(
        w.authority,
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 10 }),
    );
    w.now = w.state().tender.unwrap().retention_until.unwrap();
    w.write(w.authority, retention_request());
    let lead = Pc::new(w.device(w.hse_lead), days_after(w.now, 400), 7_000_000, Arc::new(Rail));
    lead.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let refused = lead.service.confirm_retention_shred(w.workpack_id, &w.actor(w.hse_lead));
    assert_eq!(refused, Err(AppError::Domain(DomainError::NotAllowed)), "a year after the close");
    assert!(lead.store.outbox(usize::MAX).unwrap().is_empty(), "nothing is written");
}

/// ADR-0031 decision 2: a close that names a retention shorter than this PC's own policy, as a
/// thief holding the sequencer can write, is counted at this PC's policy, never less.
#[test]
fn fr_88_a_close_with_a_shorter_retention_than_this_pcs_policy_waits_for_the_policy() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    w.write(
        w.authority,
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 }),
    );
    w.write(w.authority, retention_request());
    let held = w.now;
    let bm = Pc::new(w.device(w.bid_manager), held, 7_000_000, Arc::new(Rail));
    bm.policy.policy.lock().unwrap().retention_days_after_close = 90;
    bm.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let actor = w.actor(w.bid_manager);
    let not_yet = Err(AppError::Domain(DomainError::RetentionNotReached));
    bm.clock.set(days_after(held, 89));
    assert_eq!(bm.service.confirm_retention_shred(w.workpack_id, &actor), not_yet, "the close says zero days");
    bm.clock.set(days_after(held, 90));
    assert!(bm.service.confirm_retention_shred(w.workpack_id, &actor).is_ok(), "this PC's 90 days have passed");
}

/// A sequencer whose clock runs a hundred days ahead closes the tender in the future. Counted
/// from first holding the close, retention is over; by the close's own date it is not, and a
/// confirmation written before then would not count, so none is written.
#[test]
fn a_close_written_ahead_of_time_gets_no_confirmation_before_its_own_retention_date() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let real_now = w.now;
    w.now = days_after(real_now, 100);
    w.write(
        w.authority,
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 10 }),
    );
    w.now = w.state().tender.unwrap().retention_until.unwrap();
    w.write(w.authority, retention_request());
    let bm = Pc::new(w.device(w.bid_manager), real_now, 7_000_000, Arc::new(Rail));
    bm.service.receive(w.workpack_id, w.events.clone()).unwrap();
    bm.clock.set(days_after(real_now, 20));
    let early = bm.service.confirm_retention_shred(w.workpack_id, &w.actor(w.bid_manager));
    assert_eq!(early, Err(AppError::Domain(DomainError::RetentionNotReached)));
    bm.clock.set(days_after(real_now, 110));
    assert!(bm.service.confirm_retention_shred(w.workpack_id, &w.actor(w.bid_manager)).is_ok());
}

/// Section 11's write guard, on a PC restored from a backup: nothing is written while the store
/// lacks the last own event a listing showed, or while one of its own events waits for its past.
#[test]
fn a_pc_writes_nothing_while_it_lacks_its_last_listed_own_event_or_one_of_its_own_events_waits() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let older = w.events.clone();
    let body = document(&mut w, 31);
    let first = w.write(w.bid_manager, body);
    let body = document(&mut w, 32);
    let second = w.write(w.bid_manager, body);
    let held = w.events.clone();
    let event = |id: EventId| held.iter().find(|e| e.meta.event_id == id).unwrap().clone();
    let pc = Pc::new(w.device(w.bid_manager), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, older).unwrap();
    pc.own_history.record_listed(w.workpack_id, Some(second)).unwrap();
    let actor = w.actor(w.bid_manager);
    let next = document(&mut w, 33);

    assert_eq!(pc.service.execute(w.workpack_id, &actor, next.clone()), Err(AppError::OwnHistoryBehind));
    pc.service.receive(w.workpack_id, vec![event(second)]).unwrap();
    assert_eq!(pc.service.execute(w.workpack_id, &actor, next.clone()), Err(AppError::OwnEventWaits));
    pc.service.receive(w.workpack_id, vec![event(first)]).unwrap();
    let written = pc.service.execute(w.workpack_id, &actor, next).unwrap();
    let written = pc.store.events(w.workpack_id).unwrap().into_iter().find(|e| e.meta.event_id == written).unwrap();
    assert_eq!(written.payload.own_prev, Some(second), "the PC's own history goes on unforked");
}

/// The sequencer writes on its spine only after a pull since the app started, so a restored
/// sequencer PC first fetches the spine events it wrote before. Other PCs need no pull.
#[test]
fn the_sequencer_writes_only_after_a_pull_since_the_app_started() {
    let (w, _) = World::open_tender(|_| vec![]);
    let pc = |key: KeyId, n: u64| {
        let pc = Pc::new(w.device(key), w.now, 7_000_000 + n, Arc::new(Rail));
        pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
        pc.own_history.restart();
        pc
    };
    let (authority, bm) = (pc(w.authority, 0), pc(w.bid_manager, 100_000));
    let flag = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    let actor = w.actor(w.authority);
    assert_eq!(authority.service.execute(w.workpack_id, &actor, flag.clone()), Err(AppError::NotPulledSinceStart));
    let mut w2 = w.clone();
    bm.service.execute(w.workpack_id, &w.actor(w.bid_manager), document(&mut w2, 34)).unwrap();
    authority.service.listed(w.workpack_id, authority.device_id, &std::collections::BTreeSet::new()).unwrap();
    authority.service.execute(w.workpack_id, &actor, flag).unwrap();
}

/// What a listing showed of a PC's own events moves the record only forward along its own
/// chain: a listing that lost an event, as a deletion from the folder does, changes nothing.
#[test]
fn a_listing_moves_the_own_history_record_only_forward() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let pc = Pc::new(w.device(w.bid_manager), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let actor = w.actor(w.bid_manager);
    let first = pc.service.execute(w.workpack_id, &actor, document(&mut w, 35)).unwrap();
    let second = pc.service.execute(w.workpack_id, &actor, document(&mut w, 36)).unwrap();
    let me = pc.device_id;
    for (listed, expected) in
        [(vec![first], first), (vec![first, second], second), (vec![first], second), (vec![], second)]
    {
        pc.service.listed(w.workpack_id, me, &listed.into_iter().collect()).unwrap();
        assert_eq!(pc.own_history.last_listed(w.workpack_id).unwrap(), Some(expected));
    }
    assert_eq!(pc.service.continue_without_own_event(w.workpack_id, me), Ok(()));
    assert_eq!(pc.own_history.last_listed(w.workpack_id).unwrap(), None, "forgotten once the key holder chose so");
    let authority = w.device(w.authority);
    let refused = pc.service.continue_without_own_event(w.workpack_id, authority);
    assert_eq!(refused, Err(AppError::Domain(DomainError::NotAllowed)), "never the sequencer");
}

/// N-17: a PC that a rotation removed and that writes on is named in the receive report, and
/// each fold report reaches it once, when it is new.
#[test]
fn n_17_a_receive_names_a_removed_pcs_later_events_and_each_new_fold_report_once() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let finance = w.actor(w.finance_lead);
    let heads: Vec<EventId> = w.fold().heads.into_iter().collect();
    w.write(w.authority, EventBody::KeyEpochRotated(World::rotation(2, [finance.device_id])));
    let pc = Pc::new(id(900), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();

    let body = document(&mut w, 37);
    let late = w.forge(finance, None, heads, body);
    let report = pc.service.receive(w.workpack_id, vec![late.clone()]).unwrap();
    assert_eq!((report.removed, report.rejected), (vec![late.meta.event_id], vec![]));

    let bm = w.actor(w.bid_manager);
    let tip = w.events.iter().rev().find(|e| e.meta.device_id == bm.device_id).unwrap().meta.event_id;
    let (body_a, body_b) = (document(&mut w, 38), document(&mut w, 39));
    let (a, b) = (w.forge(bm, Some(tip), [tip], body_a), w.forge(bm, Some(tip), [tip], body_b));
    let report = pc.service.receive(w.workpack_id, vec![a.clone(), b.clone()]).unwrap();
    let branches = [a.meta.event_id, b.meta.event_id].into_iter().collect();
    assert_eq!(report.reports.forked, BTreeMap::from([(bm.device_id, branches)]), "a restore or a modified client");
    let body = document(&mut w, 40);
    let unrelated = w.forge(w.actor(w.hse_lead), None, [tip], body);
    let report = pc.service.receive(w.workpack_id, vec![unrelated]).unwrap();
    assert!(report.reports.is_empty(), "the fork was reported once: {:?}", report.reports);
}

fn hours_after(at: UtcMillis, hours: i64) -> UtcMillis {
    UtcMillis::new(at.get() + hours * 60 * 60_000).unwrap()
}

/// N-19's measure: each other PC's highest offset in the last day, `written_at` minus this PC's
/// clock when it first held the event, and the median over those PCs. One wrong clock among
/// the others cannot move it; alone, it does. The Authority's clock counts on its own.
#[test]
fn n_19_one_wrong_clock_cannot_move_the_median_but_the_authoritys_raises_the_alert() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let now = days_after(w.now, 3);
    let pc = Pc::new(w.device(w.finance_lead), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    pc.clock.set(now);
    let workpack_id = w.workpack_id;
    let offset = || pc.service.clock_offset(&[workpack_id], pc.device_id).unwrap();
    assert_eq!(offset(), None, "nobody wrote in the last day");

    w.now = days_after(now, -30);
    let body = document(&mut w, 41);
    w.write(w.hse_lead, body);
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    assert!(offset().is_some_and(kotev_app::clock_looks_wrong), "a month behind, alone: {:?}", offset());

    w.now = now;
    for (key, fingerprint) in [(w.bid_manager, 42), (w.authority, 43)] {
        let body = document(&mut w, fingerprint);
        w.write(key, body);
    }
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    assert!(offset().is_some_and(|offset| !kotev_app::clock_looks_wrong(offset)), "{:?}", offset());

    // F6: the next day the Authority, the sequencer, writes a month behind while the team writes.
    let next_day = hours_after(now, 25);
    pc.clock.set(next_day);
    w.now = next_day;
    for (key, fingerprint) in [(w.bid_manager, 44), (w.hse_lead, 45)] {
        let body = document(&mut w, fingerprint);
        w.write(key, body);
    }
    w.now = days_after(next_day, -30);
    w.write(w.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    assert!(offset().is_some_and(|offset| offset <= -30 * DAY_MS), "the sequencer a month behind: {:?}", offset());

    // Two days later only the Bid Manager writes, twenty minutes ahead; this PC writes too, and its
    // own events never count, so they cannot pull the median back in range.
    let later = days_after(next_day, 2);
    pc.clock.set(later);
    w.now = UtcMillis::new(later.get() + 20 * 60_000).unwrap();
    let body = document(&mut w, 46);
    w.write(w.bid_manager, body);
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let mut w_own = w.clone();
    pc.service.execute(w.workpack_id, &w.actor(w.finance_lead), document(&mut w_own, 47)).unwrap();
    assert_eq!(offset(), Some(20 * 60_000), "twenty minutes ahead");

    for (offset_ms, wrong) in
        [(-60 * 60_000, false), (-60 * 60_000 - 1, true), (10 * 60_000, false), (10 * 60_000 + 1, true), (0, false)]
    {
        assert_eq!(kotev_app::clock_looks_wrong(offset_ms), wrong, "{offset_ms}");
    }
}

/// Finding F5 of the unit 2b review, without the desktop: every clock is right, and this PC
/// takes the others' events hours after they wrote them, three hours later and then after a
/// weekend off. A lag its own absence explains is not clock error.
#[test]
fn f5_n_19_is_not_raised_on_a_pc_with_a_right_clock_that_takes_events_late() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let pc = Pc::new(w.device(w.finance_lead), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let workpack_id = w.workpack_id;
    let offset = || pc.service.clock_offset(&[workpack_id], pc.device_id).unwrap();
    let opened = w.now;
    for (wrote, taken, fingerprint) in [(30, 33, 48), (40, 103, 50)] {
        w.now = hours_after(opened, wrote);
        for (key, n) in [(w.bid_manager, fingerprint), (w.hse_lead, fingerprint + 1)] {
            let body = document(&mut w, n);
            w.write(key, body);
        }
        pc.clock.set(hours_after(opened, taken));
        pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
        let measured = offset().unwrap();
        assert!(!kotev_app::clock_looks_wrong(measured), "taken {} hours late: {measured}", taken - wrote);
    }
}

/// Finding F9 of the unit 2b review, ported from `review_2b_own_history.rs` without the desktop:
/// the sequencer's PC is restored from a backup, and its last event, which a listing showed, was
/// lost everywhere before any PC pulled it. As the sequencer it may not continue without it; it
/// re-anchors with the recovery key, a take-over from itself keeping the spine tip it holds, and
/// writes on. A copy of the lost event that turns up later is removed and changes nothing.
#[test]
fn f9_a_restored_sequencer_whose_last_event_is_lost_everywhere_re_anchors_and_writes_on() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let backup = w.events.clone();
    let flag = |critical| EventBody::CriticalFlagSet(CriticalFlagSet { critical });
    let lost = w.write(w.authority, flag(true));
    let lost = w.events.iter().find(|e| e.meta.event_id == lost).unwrap().clone();
    let pc = Pc::new(w.device(w.authority), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, backup).unwrap();
    pc.own_history.record_listed(w.workpack_id, Some(lost.meta.event_id)).unwrap();
    let (wp, actor) = (w.workpack_id, w.actor(w.authority));

    assert_eq!(pc.service.execute(wp, &actor, flag(false)), Err(AppError::OwnHistoryBehind));
    let refused = pc.service.continue_without_own_event(wp, actor.device_id);
    assert_eq!(refused, Err(AppError::Domain(DomainError::NotAllowed)), "never the sequencer");
    let keep = pc.service.view(wp).unwrap().spine.last().copied();
    let body = EventBody::TakeOver(TakeOver { from: actor.device_id, keep, removed: BTreeSet::new() });
    let anchor = pc.service.execute_attested(wp, &actor, body, &|_| attestation()).unwrap();
    let next = pc.service.execute(wp, &actor, flag(false)).unwrap();
    let fold = pc.service.view(wp).unwrap();
    assert_eq!(fold.sequencer, Some(actor.device_id));
    assert!(fold.spine.ends_with(&[anchor, next]), "the sequencer writes on its spine");
    let report = pc.service.receive(wp, vec![lost.clone()]).unwrap();
    assert_eq!(report.removed, vec![lost.meta.event_id], "the lost event turns up and is removed");
    assert_eq!(pc.service.view(wp).unwrap().judged, fold.judged, "and changes nothing");
}

/// The re-anchor path: `reanchor` keeps the spine tip this PC holds and clears the own-history
/// record, so the next listing starts it again; a PC that is not the sequencer is refused and
/// nothing is written, as is any take-over the fold would not accept.
#[test]
fn reanchor_keeps_the_spine_tip_and_is_refused_to_a_pc_that_is_not_the_sequencer() {
    let (w, _) = World::open_tender(|_| vec![]);
    let pc = |key: KeyId, n: u64| {
        let pc = Pc::new(w.device(key), w.now, 7_000_000 + n, Arc::new(Rail));
        pc.service.receive(w.workpack_id, w.events.clone()).unwrap();
        pc
    };
    let (authority, bm) = (pc(w.authority, 0), pc(w.bid_manager, 100_000));
    let refused = bm.service.reanchor(w.workpack_id, &w.actor(w.bid_manager), &|_| attestation());
    assert_eq!(refused, Err(AppError::Domain(DomainError::NotSequencer)));
    assert!(bm.store.outbox(usize::MAX).unwrap().is_empty(), "nothing written");

    let tip = authority.service.view(w.workpack_id).unwrap().spine.last().copied();
    authority.own_history.record_listed(w.workpack_id, tip).unwrap();
    let anchor = authority.service.reanchor(w.workpack_id, &w.actor(w.authority), &|_| attestation()).unwrap();
    let written = authority.store.events(w.workpack_id).unwrap().into_iter().find(|e| e.meta.event_id == anchor);
    let body = written.map(|e| e.payload.body);
    let from = w.device(w.authority);
    assert_eq!(body, Some(EventBody::TakeOver(TakeOver { from, keep: tip, removed: BTreeSet::new() })));
    assert_eq!(authority.own_history.last_listed(w.workpack_id).unwrap(), None);
}

/// Suspected in the unit 2b review, and true: a PC that a rotation removed could avoid N-17 by
/// naming an event nobody holds, because its event then waits instead of counting as removed.
/// A waiting event of a removed device is not in what the removal keeps, so it is reported.
#[test]
fn n_17_a_removed_pc_that_names_a_missing_event_is_still_reported() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let finance = w.actor(w.finance_lead);
    w.write(w.authority, EventBody::KeyEpochRotated(World::rotation(2, [finance.device_id])));
    let pc = Pc::new(id(900), w.now, 7_000_000, Arc::new(Rail));
    pc.service.receive(w.workpack_id, w.events.clone()).unwrap();

    let missing = EventId::from_bytes([0xee; 32]);
    let body = document(&mut w, 52);
    let late = w.forge(finance, None, [missing], body);
    let report = pc.service.receive(w.workpack_id, vec![late.clone()]).unwrap();
    assert_eq!(report.waiting, vec![late.meta.event_id], "it waits for the missing event");
    assert_eq!(report.removed, vec![late.meta.event_id], "and the removed PC still writing is reported");
}

/// Suspected in the unit 2b review, and disproved: `confirm_retention_shred` reads the close in
/// store order, but only among the events the fold applied, so a refused close this PC held
/// earlier never starts the retention count.
#[test]
fn a_retention_confirmation_counts_from_the_close_the_fold_applied_not_the_first_one_stored() {
    let (mut w, _) = World::open_tender(|_| vec![]);
    let close = |retention_days| {
        EventBody::OutcomeRecorded(OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days })
    };
    let heads: Vec<EventId> = w.fold().heads.into_iter().collect();
    let refused = w.forge(w.actor(w.bid_manager), None, heads, close(10));
    let first_held = w.now;
    let bm = Pc::new(w.device(w.bid_manager), first_held, 7_000_000, Arc::new(Rail));
    bm.policy.policy.lock().unwrap().retention_days_after_close = 10;
    bm.service.receive(w.workpack_id, w.events.iter().cloned().chain([refused.clone()]).collect()).unwrap();

    w.write(w.authority, close(10));
    w.now = w.state().tender.unwrap().retention_until.unwrap();
    w.write(w.authority, retention_request());
    let applied_held = days_after(first_held, 5);
    bm.clock.set(applied_held);
    bm.service.receive(w.workpack_id, w.events.clone()).unwrap();
    let rejected: Vec<EventId> = bm.service.view(w.workpack_id).unwrap().rejected().map(|r| r.event_id).collect();
    assert!(rejected.contains(&refused.meta.event_id), "only the sequencer closes a tender");

    let actor = w.actor(w.bid_manager);
    bm.clock.set(days_after(first_held, 10));
    let early = bm.service.confirm_retention_shred(w.workpack_id, &actor);
    assert_eq!(early, Err(AppError::Domain(DomainError::RetentionNotReached)), "ten days after the refused close");
    bm.clock.set(days_after(applied_held, 10));
    assert!(bm.service.confirm_retention_shred(w.workpack_id, &actor).is_ok(), "ten days after the applied close");
}
