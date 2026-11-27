#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! A key holder with a modified client, end to end through real stores, real cryptography and
//! a shared folder. Each test is an attack an independent review ran, turned into the rule
//! that stops it. The letter that starts a test's name is the rule of ADR-0024 it pins.

mod common;

use std::fs;

use std::collections::BTreeMap;

use common::{Peer, scripted, shared_folder, team_on};
use kotev_app::AppError;
use kotev_app::ports::{Clock as _, ObjectName, Transport as _};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::{ContentKey, KeyVault as _, envelope};
use kotev_domain::DomainError;
use kotev_domain::event::{
    CriticalFlagSet, EventBody, EventMeta, EventPayload, MissingItemOpened, PAYLOAD_SCHEMA_VERSION, RecordedEvent,
    SectionSeed, TenderCreated,
};
use kotev_domain::hlc::Hlc;
use kotev_domain::ids::{CreationNonce, EventId, ReqId, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::time::UtcMillis;
use kotev_sync::FolderTransport;
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, text};

fn flag(critical: bool) -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical })
}

/// An event as a PC's modified client writes it: any number, clock value and parents.
fn signed_by(pc: &Peer, wp: WorkpackId, seq: u64, hlc: Hlc, parents: Vec<EventId>, body: EventBody) -> RecordedEvent {
    RecordedEvent {
        meta: EventMeta {
            event_id: id(9_900_000 + seq),
            workpack_id: wp,
            key_epoch: 1,
            device_id: pc.device_id(),
            seq,
            hlc,
        },
        payload: EventPayload {
            v: PAYLOAD_SCHEMA_VERSION,
            author_key_id: pc.key_id,
            created_at: pc.clock.now(),
            prev_event_ids: parents,
            body,
        },
    }
}

/// A missing item its section's owner may open, so only the fold's order rules can refuse it.
fn missing_item(owner: &Peer, req_id: ReqId) -> EventBody {
    EventBody::MissingItemOpened(MissingItemOpened {
        item_id: id(9_900_900),
        req_id,
        brief: text("Audited accounts"),
        required_format: None,
        standard_ref: None,
        source_hint: None,
        owner_key_id: owner.key_id,
        due_date: None,
    })
}

/// Seals the event under the first key, which the PC holds, and puts it into the Work Pack.
fn put_sealed(pc: &Peer, transport: &FolderTransport, event: &RecordedEvent) {
    let wp = event.meta.workpack_id;
    let key = pc.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let sealed = envelope::seal(event, &key, &pc.identity, &SeededEntropy::new(3)).unwrap();
    transport.put(wp, &ObjectName::event(event.meta.event_id), &sealed).unwrap();
}

#[test]
fn b_a_removed_pc_that_back_dates_an_event_under_its_old_key_is_refused_on_every_pc() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, authority, hse) = (team.workpack_id(), world.authority, world.hse_lead);
    let honest = team.fold(authority).state;
    let hse_req = honest.requirements.values().find(|r| r.section_id == world.hse_section).unwrap().req_id;

    let old_pc = team.hand_over(hse, id(203));
    let last_seq = team.fold(authority).seqs[&old_pc.device_id()];
    team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), [old_pc.device_id()].into()).unwrap();
    team.round(authority);

    // The old PC still holds the first key. It writes one more event, dated just after the
    // tender was created, long before the rotation that removed it.
    let created = world.events[0].clone();
    let back_dated = Hlc::new(created.meta.hlc.wall_ms(), 1);
    let forged =
        signed_by(&old_pc, wp, last_seq + 1, back_dated, vec![created.meta.event_id], missing_item(&old_pc, hse_req));
    put_sealed(&old_pc, &transport, &forged);

    for (key, peer) in &team.peers {
        let report = peer.pull(wp);
        let refused: Vec<_> = report.rejected.iter().map(|r| (r.event_id, r.reason.clone())).collect();
        assert_eq!(refused, vec![(forged.meta.event_id, DomainError::NotAllowed)], "{key}");
        let state = peer.fold(wp).state;
        assert!(state.missing_items.is_empty(), "{key}: nothing of it applies");
        assert_eq!(state.removed_devices, BTreeMap::from([(old_pc.device_id(), last_seq)]), "{key}");
    }
}

#[test]
fn d_an_event_with_the_largest_clock_value_is_held_by_every_pc_and_the_tender_goes_on() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let attacker = team.peer(world.finance_lead);

    // The finance lead's own client: an event the rules allow, with the last clock value
    // there is, sealed and signed as itself. Stored and applied, it would leave no later
    // clock value for anyone.
    let fold = attacker.fold(wp);
    let finance_req = fold.state.requirements.values().find(|r| r.section_id == world.finance_section).unwrap().req_id;
    let seq = fold.seqs.get(&attacker.device_id()).copied().unwrap_or(0) + 1;
    let parents = fold.heads.iter().copied().collect();
    let poison =
        signed_by(attacker, wp, seq, Hlc::new(u64::MAX, u16::MAX), parents, missing_item(attacker, finance_req));
    put_sealed(attacker, &transport, &poison);

    for key in [world.authority, world.hse_lead] {
        let report = team.peer(key).pull(wp);
        assert_eq!(report.held, [poison.meta.event_id], "{key}: held at the boundary");
        assert!(report.stored.is_empty() && report.refused.is_empty(), "{key}: {report:?}");
    }

    // The Authority works on as normal: its event is written, pushed, pulled and applied.
    team.set_clocks(UtcMillis::new(world.now.get() + 60_000).unwrap());
    let flagged = team.write(world.authority, flag(true));
    assert_eq!(team.peer(world.authority).sync.push().stopped, None);
    assert_eq!(team.peer(world.hse_lead).pull(wp).stored, [flagged]);
    for key in [world.authority, world.hse_lead] {
        let fold = team.fold(key);
        assert_eq!(fold.pending, [] as [EventId; 0], "{key}: nothing waits behind the held event");
        assert!(fold.applied.contains(&flagged) && fold.state.tender.unwrap().critical, "{key}");
        assert!(fold.state.missing_items.is_empty(), "{key}: the held event is not part of the tender");
    }
}

fn tender(world: &World) -> TenderCreated {
    TenderCreated {
        nonce: World::creation_nonce(),
        tender_id: id(70),
        org_id: id(71),
        title: text("Gas Pipeline EPC, Lot 2"),
        buyer: None,
        reference_no: None,
        jurisdiction: None,
        sections: vec![SectionSeed {
            section_id: world.hse_section,
            department: Department::Hse,
            owner_key_id: world.hse_lead,
        }],
    }
}

#[test]
fn c_a_key_of_an_insiders_own_making_in_another_pcs_first_slot_is_refused_and_reported() {
    let (dir, transport) = shared_folder();
    let world = World::new();
    let team = team_on(world.clone(), &transport);
    let wp = team.workpack_id();
    let (creator, attacker, victim) =
        (team.peer(world.bid_manager), team.peer(world.finance_lead), team.peer(world.hse_lead));
    let created = creator.sync.open_work_pack(wp, &creator.actor(), tender(&world)).unwrap();

    // The finance lead wins the HSE lead's slot before the creator delivers: a key of its
    // own, with a nonce of its own, signed as itself.
    let own_key = ContentKey::first(wp, &SeededEntropy::new(77)).unwrap();
    let victim_public = victim.identity.public().unwrap();
    let own_nonce = Some(CreationNonce::from_bytes([9; 16]));
    for (seed, nonce) in [(78, None), (79, own_nonce), (80, Some(World::creation_nonce()))] {
        let forged = grant::issue(
            &own_key,
            GrantTo::Device(&victim_public),
            &attacker.identity,
            nonce,
            &SeededEntropy::new(seed),
        )
        .unwrap();
        let slot = dir.path().join(wp.to_string()).join(forged.name.as_str());
        transport.put(wp, &forged.name, &forged.bytes).unwrap();
        assert_eq!(creator.sync.push().stopped, None, "the creator's push treats the taken slot as delivered");

        let report = victim.pull(wp);
        assert_eq!(report.refused, vec![(forged.name.clone(), grant::GRANTER_NOT_ALLOWED)], "{nonce:?}");
        assert_eq!(victim.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().map(|_| ()), None);
        fs::remove_file(slot).unwrap();
    }

    // With the name freed, the creator's grant fills the slot and the victim reads the tender.
    creator.sync.deliver_keys(wp, 1).unwrap();
    let report = victim.pull(wp);
    assert_eq!((report.stored, report.refused), (vec![created], Vec::new()));
    let held = victim.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let creators = creator.store.load(held.id()).unwrap().unwrap();
    assert_eq!(held.to_keystore_bytes()[..], creators.to_keystore_bytes()[..], "the creator's key, not the insider's");
    assert!(victim.fold(wp).state.tender.is_some());
}

#[test]
fn c_only_the_pc_that_derives_a_work_pack_id_opens_that_work_pack() {
    let (_dir, transport) = shared_folder();
    let world = World::new();
    let team = team_on(world.clone(), &transport);
    let wp = team.workpack_id();
    let (creator, second) = (team.peer(world.bid_manager), team.peer(world.finance_lead));

    // The ID is derived from the Bid Manager's PC, so no other PC can open it, whatever nonce it names.
    for nonce in [World::creation_nonce(), CreationNonce::from_bytes([9; 16])] {
        let taken_over = second.sync.open_work_pack(wp, &second.actor(), TenderCreated { nonce, ..tender(&world) });
        assert_eq!(taken_over, Err(AppError::Port(envelope::NOT_THE_CREATOR)));
    }
    assert!(!second.holds_key(wp, 1), "and no first key is left behind");
    assert_eq!(second.queued(), Vec::new());

    creator.sync.open_work_pack(wp, &creator.actor(), tender(&world)).unwrap();
    assert_eq!(creator.sync.push().stopped, None);
    assert_eq!(second.pull(wp).refused, Vec::new());
    assert_eq!(second.fold(wp).state.sections[&world.hse_section].owner_key_id, world.hse_lead);
}
