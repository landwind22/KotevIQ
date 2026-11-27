//! The Work Pack use cases, run on simulated PCs wired to in-memory adapters.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::BTreeMap;
use std::sync::Arc;

use kotev_app::ports::{AuditLog, WorkPackStore};
use kotev_app::{AppError, MAX_CLOCK_AHEAD_MS, Notice, ReceiveReport};
use kotev_domain::DomainError;
use kotev_domain::audit::verify_chain;
use kotev_domain::event::{CriticalFlagSet, EventBody, RecordedEvent};
use kotev_domain::hlc::Hlc;
use kotev_domain::ids::KeyId;
use kotev_domain::org::{Actor, Role};
use kotev_domain::readiness::Band;
use kotev_domain::tender::RequirementStatus;
use kotev_domain::time::UtcMillis;
use kotev_readiness::Rail;
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{evidence, id};
use kotev_testkit::{Pc, ReqSpec, World};

/// One simulated PC per key holder of the scripted organisation. Each owner has marked
/// the sections publishable, as they would before their first publish.
fn pcs(world: &World) -> BTreeMap<KeyId, Pc> {
    [world.authority, world.bid_manager, world.hse_lead, world.finance_lead]
        .into_iter()
        .enumerate()
        .map(|(n, key)| {
            let base = 5_000_000 + 100_000 * u64::try_from(n).unwrap();
            let pc = Pc::new(world.device(key), world.roster.clone(), world.now, base, Arc::new(Rail));
            pc.policy.mark_publishable(world.hse_section);
            pc.policy.mark_publishable(world.finance_section);
            (key, pc)
        })
        .collect()
}

/// Uploads everything in one PC's outbox to every other PC, as a sync round would.
fn sync_from(pcs: &BTreeMap<KeyId, Pc>, sender: KeyId, world: &World) {
    let outbox: Vec<RecordedEvent> = pcs[&sender].store.outbox(usize::MAX).unwrap();
    for (key, pc) in pcs {
        if *key != sender {
            pc.service.receive(world.workpack_id, outbox.clone()).unwrap();
        }
    }
    for event in &outbox {
        pcs[&sender].store.mark_uploaded(event.meta.event_id).unwrap();
    }
}

/// Runs the scripted history through real services: each author's PC executes the command,
/// then syncs. Returns the PCs at the end.
fn replay(world: &World) -> BTreeMap<KeyId, Pc> {
    let pcs = pcs(world);
    for event in &world.events {
        let author = event.payload.author_key_id;
        for pc in pcs.values() {
            pc.clock.set(event.payload.created_at);
        }
        pcs[&author].service.execute(world.workpack_id, &world.actor(author), event.payload.body.clone()).unwrap();
        sync_from(&pcs, author, world);
    }
    pcs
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
    let pcs = replay(&world);
    for pc in pcs.values() {
        let fold = pc.service.view(world.workpack_id).unwrap();
        assert_eq!(fold.state, world.state());
        assert!(fold.rejected.is_empty() && fold.pending.is_empty());
        assert!(pc.store.outbox(usize::MAX).unwrap().is_empty(), "everything written was uploaded");
    }
}

#[test]
fn a_command_commits_its_event_outbox_row_read_model_and_audit_entry_together() {
    let world = scripted();
    let pcs = pcs(&world);
    let bid_manager = &pcs[&world.bid_manager];
    let create = world.events[0].payload.body.clone();
    let event_id = bid_manager.service.execute(world.workpack_id, &world.actor(world.bid_manager), create).unwrap();

    let stored = bid_manager.store.events(world.workpack_id).unwrap();
    assert_eq!(stored.iter().map(|e| e.meta.event_id).collect::<Vec<_>>(), [event_id]);
    assert_eq!(bid_manager.store.outbox(10).unwrap(), stored);
    let (state, _) = bid_manager.store.read_model(world.workpack_id).unwrap();
    assert!(state.tender.is_some());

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

#[test]
fn a_command_from_an_actor_the_roster_does_not_name_is_refused_before_anything_is_written() {
    let world = scripted();
    let pcs = pcs(&world);
    let lead = &pcs[&world.hse_lead];
    let create = world.events[0].payload.body.clone();
    let real = world.actor(world.bid_manager);
    let impostors = [
        Actor { device_id: world.device(world.hse_lead), ..real },
        Actor { role: Role::Authority, ..real },
        Actor { key_id: id(999), ..real },
    ];
    for impostor in impostors {
        let refused = lead.service.execute(world.workpack_id, &impostor, create.clone());
        assert_eq!(refused, Err(AppError::Domain(DomainError::UnknownAuthor)), "{impostor:?}");
    }
    assert_eq!(lead.store.events(world.workpack_id).unwrap(), [] as [RecordedEvent; 0]);
    assert_eq!(lead.store.outbox(10).unwrap(), [] as [RecordedEvent; 0]);
}

#[test]
fn a_failed_commit_leaves_nothing_behind_and_the_retry_succeeds() {
    let world = scripted();
    let pcs = pcs(&world);
    let bid_manager = &pcs[&world.bid_manager];
    let create = world.events[0].payload.body.clone();
    let actor = world.actor(world.bid_manager);

    bid_manager.store.fail_next_commit();
    assert!(matches!(bid_manager.service.execute(world.workpack_id, &actor, create.clone()), Err(AppError::Port(_))));
    assert_eq!(bid_manager.store.events(world.workpack_id).unwrap(), [] as [kotev_domain::event::RecordedEvent; 0]);
    assert_eq!(bid_manager.store.records().unwrap(), [] as [kotev_domain::audit::AuditRecord; 0]);

    bid_manager.service.execute(world.workpack_id, &actor, create).unwrap();
    assert_eq!(bid_manager.store.events(world.workpack_id).unwrap().len(), 1);
}

#[test]
fn fr_86_nothing_is_published_from_a_section_marked_private() {
    let mut world = scripted();
    let pcs = replay(&world);
    let lead = &pcs[&world.hse_lead];
    let before = lead.store.events(world.workpack_id).unwrap().len();

    lead.policy.mark_private(world.hse_section);
    let version = EventBody::SectionVersionPublished(world.version_body(world.hse_section));
    let actor = world.actor(world.hse_lead);
    assert_eq!(lead.service.execute(world.workpack_id, &actor, version.clone()), Err(AppError::SectionPrivate));
    assert_eq!(lead.store.events(world.workpack_id).unwrap().len(), before);
    assert!(lead.store.outbox(10).unwrap().is_empty(), "private work never reaches the outbox");

    lead.policy.mark_publishable(world.hse_section);
    lead.service.execute(world.workpack_id, &actor, version).unwrap();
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
    let pcs = replay(&world);
    let authority = &pcs[&world.authority];
    let live = authority.store.read_model(world.workpack_id).unwrap();

    authority.store.drop_read_models();
    assert!(authority.store.read_model(world.workpack_id).is_none());
    authority.service.rebuild(world.workpack_id).unwrap();

    assert_eq!(authority.store.read_model(world.workpack_id).unwrap(), live);
}

#[test]
fn e_01_a_band_or_gate_change_raises_a_readiness_notice() {
    let (mut world, reqs) = World::open_tender(|w| vec![ReqSpec::pass_fail(w.hse_section)]);
    let pcs = replay(&world);
    let lead = &pcs[&world.hse_lead];
    let mut notices = lead.bus.subscribe();

    let version = world.publish(world.hse_lead, world.hse_section);
    let met = World::entry(reqs[0], RequirementStatus::Met, vec![evidence(1, None)]);
    let manifest = kotev_domain::event::ManifestPublished { version_id: version, entries: vec![met] };
    let actor = world.actor(world.hse_lead);
    let publish = world.events.last().unwrap().payload.body.clone();
    lead.service.execute(world.workpack_id, &actor, publish).unwrap();
    lead.service.execute(world.workpack_id, &actor, EventBody::ManifestPublished(manifest)).unwrap();

    let mut seen = Vec::new();
    while let Ok(notice) = notices.try_recv() {
        seen.push(notice);
    }
    let changes: Vec<_> = seen.iter().filter(|n| matches!(n, Notice::ReadinessChanged { .. })).collect();
    assert_eq!(
        changes,
        [&Notice::ReadinessChanged { workpack_id: world.workpack_id, band: Some(Band::Go), blocked: false }]
    );
    assert_eq!(seen.iter().filter(|n| matches!(n, Notice::EventsCommitted { local: true, .. })).count(), 2);
}

fn at(millis: i64) -> UtcMillis {
    UtcMillis::new(millis).unwrap()
}

#[test]
fn d_an_event_whose_clock_is_more_than_ten_minutes_ahead_is_held_until_this_pcs_clock_catches_up() {
    let mut world = scripted();
    let pcs = pcs(&world);
    let hse = &pcs[&world.hse_lead];
    hse.service.receive(world.workpack_id, world.events.clone()).unwrap();
    let held_before = hse.store.events(world.workpack_id).unwrap().len();

    // The Authority's PC clock runs an hour ahead of this one.
    let here = world.now;
    world.now = at(here.get() + 3_600_000);
    let ahead = world.write(world.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    let event = world.events.last().unwrap().clone();
    let event_time = i64::try_from(event.meta.hlc.wall_ms()).unwrap();

    for clock in [here, at(event_time - MAX_CLOCK_AHEAD_MS - 1)] {
        hse.clock.set(clock);
        let report = hse.service.receive(world.workpack_id, vec![event.clone()]).unwrap();
        assert_eq!(report, ReceiveReport { held: vec![ahead], ..ReceiveReport::default() });
        assert_eq!(hse.store.events(world.workpack_id).unwrap().len(), held_before, "a held event is not stored");
        assert!(!hse.service.view(world.workpack_id).unwrap().state.tender.unwrap().critical);
    }

    hse.clock.set(at(event_time - MAX_CLOCK_AHEAD_MS));
    let report = hse.service.receive(world.workpack_id, vec![event]).unwrap();
    assert_eq!(report, ReceiveReport { stored: vec![ahead], ..ReceiveReport::default() }, "ten minutes is in reach");
    assert!(hse.service.view(world.workpack_id).unwrap().state.tender.unwrap().critical);
}

#[test]
fn d_an_event_with_the_largest_clock_value_is_never_stored_so_writing_goes_on() {
    let mut world = scripted();
    let pcs = pcs(&world);
    let authority = &pcs[&world.authority];
    authority.service.receive(world.workpack_id, world.events.clone()).unwrap();

    // A member's modified client signs an event the rules allow, with the last clock value there is.
    let version = world.version_body(world.finance_section);
    let mut poison = world.draft(world.finance_lead, EventBody::SectionVersionPublished(version)).unwrap();
    poison.meta.hlc = Hlc::new(u64::MAX, u16::MAX);
    let report = authority.service.receive(world.workpack_id, vec![poison.clone()]).unwrap();
    assert_eq!(report.held, [poison.meta.event_id]);

    let flag = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    let written = authority.service.execute(world.workpack_id, &world.actor(world.authority), flag);
    assert!(written.is_ok(), "{written:?}");
    assert!(authority.service.view(world.workpack_id).unwrap().state.tender.unwrap().critical);
}

#[test]
fn a_synced_event_that_breaks_a_rule_is_stored_reported_and_not_applied() {
    let mut world = scripted();
    let pcs = pcs(&world);
    let authority = &pcs[&world.authority];
    authority.service.receive(world.workpack_id, world.events.clone()).unwrap();
    let mut notices = authority.bus.subscribe();

    let mut forged =
        world.draft(world.authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true })).unwrap();
    forged.meta.device_id = world.device(world.hse_lead);
    forged.meta.seq = world.fold().seqs[&forged.meta.device_id] + 1;
    let report = authority.service.receive(world.workpack_id, vec![forged.clone()]).unwrap();

    assert_eq!(report.stored, [forged.meta.event_id]);
    assert_eq!(report.rejected.iter().map(|r| r.reason.clone()).collect::<Vec<_>>(), [DomainError::UnknownAuthor]);
    assert!(!authority.service.view(world.workpack_id).unwrap().state.tender.unwrap().critical);
    let rejected = Notice::EventsRejected { workpack_id: world.workpack_id, event_ids: vec![forged.meta.event_id] };
    assert!(std::iter::from_fn(|| notices.try_recv().ok()).any(|n| n == rejected));
}

#[test]
fn events_addressed_to_another_work_pack_are_ignored() {
    let world = scripted();
    let pcs = pcs(&world);
    let authority = &pcs[&world.authority];
    let report = authority.service.receive(id(999), world.events.clone()).unwrap();
    assert_eq!(report.stored, [] as [kotev_domain::ids::EventId; 0]);
    assert_eq!(authority.store.events(id(999)).unwrap(), [] as [kotev_domain::event::RecordedEvent; 0]);
}

#[test]
fn c_14_the_audit_log_of_a_whole_bid_verifies_and_names_each_action() {
    let world = scripted();
    let pcs = replay(&world);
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
    assert_eq!(early.pending, [last.meta.event_id]);
    assert_eq!(authority.service.view(world.workpack_id).unwrap().state.tender, None);

    let rest = authority.service.receive(world.workpack_id, earlier.to_vec()).unwrap();
    assert_eq!(rest.pending, []);
    assert_eq!(authority.service.view(world.workpack_id).unwrap().state, world.state());
}

#[test]
fn fr_86_a_section_is_private_until_its_owner_marks_it_publishable() {
    let (mut world, _) = World::open_tender(|_| vec![]);
    let lead = Pc::new(world.device(world.hse_lead), world.roster.clone(), world.now, 9_000_000, Arc::new(Rail));
    lead.service.receive(world.workpack_id, world.events.clone()).unwrap();

    let version = EventBody::SectionVersionPublished(world.version_body(world.hse_section));
    let refused = lead.service.execute(world.workpack_id, &world.actor(world.hse_lead), version);
    assert_eq!(refused, Err(AppError::SectionPrivate));
    assert_eq!(lead.store.outbox(10).unwrap(), []);
}
