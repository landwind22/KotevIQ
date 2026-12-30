#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! A key holder with a modified client, end to end through real stores, real cryptography and
//! a shared folder. Each test is an attack an independent review ran, turned into the rule
//! that stops it.

mod common;

use std::fs;

use std::collections::{BTreeMap, BTreeSet};

use common::{Peer, scripted, shared_folder, team_on};
use kotev_app::ports::{Clock as _, EventNames as _, ObjectName, Transport as _, WorkPackStore as _};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::names::payload_hash;
use kotev_crypto::{ContentKey, KeyVault as _, Sha256Names, envelope};
use kotev_domain::event::{
    CriticalFlagSet, DocumentAdded, Draft, EventBody, EventPayload, MissingItemOpened, RULES_VERSION, RecordedEvent,
    SectionSeed, TenderCreated,
};
use kotev_domain::fold::Standing;
use kotev_domain::ids::{ContentHash, EventId, ReqId, Salt, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_domain::time::UtcMillis;
use kotev_sync::FolderTransport;
use kotev_testkit::World;
use kotev_testkit::fixtures::{id, sha, text, ts};

fn flag(critical: bool) -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical })
}

/// An event as a PC's modified client writes it: any previous own event, links and time. Its
/// name is still the hash of what it says, because no PC opens one that is not.
fn signed_by(
    pc: &Peer,
    wp: WorkpackId,
    own_prev: Option<EventId>,
    after: Vec<EventId>,
    written_at: UtcMillis,
    body: EventBody,
) -> RecordedEvent {
    let payload = EventPayload {
        rules: RULES_VERSION,
        salt: Salt::from_bytes([9; 16]),
        author_key_id: pc.key_id,
        office: pc.actor().role,
        own_prev,
        after: after.into_iter().chain(own_prev).collect(),
        written_at,
        order: Vec::new(),
        key_commitment: None,
        body,
    };
    Sha256Names.name(Draft { workpack_id: wp, key_epoch: 1, device_id: pc.device_id(), payload })
}

/// The last event of `pc`'s own device that `pc` holds.
fn own_tip(pc: &Peer, wp: WorkpackId) -> Option<EventId> {
    let fold = pc.fold(wp);
    fold.judged.iter().rev().map(|j| j.event_id).find(|id| {
        pc.store.events(wp).unwrap().iter().any(|e| e.meta.event_id == *id && e.meta.device_id == pc.device_id())
    })
}

/// The team's creation event, as a PC holds it.
fn creation(pc: &Peer, wp: WorkpackId) -> RecordedEvent {
    let events = pc.store.events(wp).unwrap();
    events.into_iter().find(|e| matches!(e.payload.body, EventBody::TenderCreated(_))).unwrap()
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

/// Seals the event under the first key, which the PC holds.
fn sealed(pc: &Peer, event: &RecordedEvent) -> Vec<u8> {
    let key = pc.store.load(ContentKeyId { workpack_id: event.meta.workpack_id, epoch: 1 }).unwrap().unwrap();
    envelope::seal(event, &key, &pc.identity, &SeededEntropy::new(3)).unwrap()
}

/// Seals the event and puts it into the Work Pack under its name.
fn put_sealed(pc: &Peer, transport: &FolderTransport, event: &RecordedEvent) {
    transport.put(event.meta.workpack_id, &ObjectName::event(event.meta.event_id), &sealed(pc, event)).unwrap();
}

fn document(n: u64, fingerprint: u8) -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(8_000_000 + n),
        file_name: text("Addendum 1.pdf"),
        sha256: sha(fingerprint),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

/// F3 end to end (independent review). The transport refuses to overwrite an object, so a
/// key holder with write access to the shared folder overwrites the file itself with a second
/// envelope it signed. That envelope does not hash to the name it sits under, so every PC
/// refuses it there, and no PC holds two bodies under one name. Once the first envelope is
/// back where it was, every PC holds and folds the same events.
#[test]
fn f3_an_overwritten_file_in_the_shared_folder_is_refused_and_no_name_holds_two_events() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let insider = team.peer(world.finance_lead);
    let fold = insider.fold(wp);
    let parents: Vec<EventId> = fold.heads.iter().copied().collect();
    let own = own_tip(insider, wp);
    let now = insider.clock.now();
    let first = signed_by(insider, wp, own, parents.clone(), now, document(1, 201));
    let second = signed_by(insider, wp, own, parents, now, document(2, 202));
    assert_ne!(first.meta.event_id, second.meta.event_id, "one header, two payloads, two names");

    put_sealed(insider, &transport, &first);
    team.peer(world.hse_lead).pull(wp);
    let name = ObjectName::event(first.meta.event_id);
    let file = dir.path().join(wp.to_string()).join(name.as_str());
    let original = fs::read(&file).unwrap();
    assert!(transport.put(wp, &name, &sealed(insider, &second)).is_err(), "the transport refuses the overwrite");
    fs::write(&file, sealed(insider, &second)).unwrap();

    let report = team.peer(world.authority).pull(wp);
    assert_eq!(report.refused, [(name, envelope::WRONG_NAME)], "the second body under the first name");
    let held = |key| {
        let events = team.peer(key).store.events(wp).unwrap();
        events.into_iter().map(|e| (e.meta.event_id, e)).collect::<BTreeMap<_, _>>()
    };
    for key in [world.authority, world.hse_lead] {
        let event = held(key).get(&first.meta.event_id).cloned();
        assert!(event.is_none_or(|e| e == first), "{key}: under the first name only the first body");
    }

    fs::write(&file, original).unwrap();
    put_sealed(insider, &transport, &second);
    for peer in team.peers.values() {
        peer.pull(wp);
    }
    let documents = |key| team.fold(key).state.documents.into_keys().collect::<BTreeSet<_>>();
    assert_eq!(held(world.authority), held(world.hse_lead), "every PC holds the same events");
    assert_eq!(documents(world.authority), documents(world.hse_lead), "and folds them alike");
}

/// Another PC of the team has the next version of the app. Nothing is wrong with what it writes, but a PC that was removed
/// must not hide behind the same words.
#[test]
fn adr_0096_an_event_of_a_newer_version_waits_for_an_update_unless_a_removed_pc_wrote_it() {
    for is_hidden in [false, true] {
        let (dir, transport) = shared_folder();
        let world = scripted();
        let mut team = team_on(world.clone(), &transport);
        team.replay(&world.events);
        let (wp, authority, hse, reader) = (team.workpack_id(), world.authority, world.hse_lead, world.bid_manager);
        let key = team.peer(hse).store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
        let next = br#"{"rules":1,"type":"SomethingNew","body":{"field":true}}"#;
        let (event_id, bytes) =
            envelope::seal_any(next, &key, &team.peer(hse).identity, &SeededEntropy::new(3)).unwrap();
        let name = ObjectName::event(event_id);
        transport.put(wp, &name, &bytes).unwrap();

        let writer = team.peer(hse).device_id();
        for _ in 0..2 {
            let report = team.peer(reader).pull(wp);
            assert_eq!(report.from_a_newer_app, BTreeMap::from([(name.clone(), writer)]), "each pull asks for it");
            assert_eq!((report.refused, report.stored), (vec![], vec![]));
            assert_eq!(transport.get(wp, &name).unwrap(), bytes, "it stays where it is");
        }

        let old_pc = team.hand_over(hse, id(203));
        if is_hidden {
            // The reader learns of the rotation, and not of the directory that lists the old PC as inactive.
            let peer = team.peer(authority);
            peer.sync.rotate_key(wp, &peer.actor(), [old_pc.device_id()].into()).unwrap();
        }
        team.peer(authority).sync.push();
        team.peer(authority).pull(wp);
        if is_hidden {
            let newest = dir.path().join(wp.to_string()).join(ObjectName::directory(2).as_str());
            fs::remove_file(newest).unwrap();
        }
        let report = team.peer(reader).pull(wp);
        assert_eq!(report.from_a_newer_app, BTreeMap::new(), "hidden: {is_hidden}");
        assert!(report.refused.contains(&(name, envelope::UNKNOWN_SCHEMA)), "hidden: {is_hidden}: {report:?}");
    }
}

#[test]
fn a_removed_pc_that_back_dates_an_event_under_its_old_key_changes_nothing_on_any_pc() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, authority, hse) = (team.workpack_id(), world.authority, world.hse_lead);
    let honest = team.fold(authority).state;
    let hse_req = honest.requirements.values().find(|r| r.section_id == world.hse_section).unwrap().req_id;

    let old_pc = team.hand_over(hse, id(203));
    let own = own_tip(&old_pc, wp);
    team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), [old_pc.device_id()].into()).unwrap();
    team.round(authority);

    // The old PC still holds the first key. It writes one more event, dated just after the
    // tender was created, long before the rotation that removed it.
    let created = creation(team.peer(authority), wp);
    let back_dated = UtcMillis::new(created.payload.written_at.get() + 1).unwrap();
    let forged = signed_by(&old_pc, wp, own, vec![created.meta.event_id], back_dated, missing_item(&old_pc, hse_req));
    put_sealed(&old_pc, &transport, &forged);

    for (key, peer) in &team.peers {
        let report = peer.pull(wp);
        assert_eq!(report.stored, [forged.meta.event_id], "{key}: stored, as every event is");
        assert!(report.rejected.is_empty(), "{key}: a removed event is not judged at all");
        let fold = peer.fold(wp);
        assert!(fold.removed.contains(&forged.meta.event_id), "{key}");
        assert!(fold.state.missing_items.is_empty(), "{key}: nothing of it applies");
        assert_eq!(fold.state.removed_devices, BTreeSet::from([old_pc.device_id()]), "{key}");
    }
}

#[test]
fn an_event_written_at_the_far_end_of_time_is_bounded_by_the_spine_and_the_tender_goes_on() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let attacker = team.peer(world.finance_lead);

    // The finance lead's own client: an event the rules allow, written at the far end of time,
    // sealed and signed as itself. No PC holds it back; the spine bounds its time.
    let fold = attacker.fold(wp);
    let finance_req = fold.state.requirements.values().find(|r| r.section_id == world.finance_section).unwrap().req_id;
    let parents = fold.heads.iter().copied().collect();
    let far = ts("9999-12-30T00:00:00Z");
    let poison = signed_by(attacker, wp, own_tip(attacker, wp), parents, far, missing_item(attacker, finance_req));
    put_sealed(attacker, &transport, &poison);

    for key in [world.authority, world.hse_lead] {
        let report = team.peer(key).pull(wp);
        assert_eq!(report.stored, [poison.meta.event_id], "{key}: stored, no clock hold");
        assert!(report.refused.is_empty(), "{key}: {report:?}");
    }

    // The Authority works on as normal: its spine event closes the batch and bounds the time.
    team.set_clocks(UtcMillis::new(world.now.get() + 60_000).unwrap());
    let flagged = team.write(world.authority, flag(true));
    assert_eq!(team.peer(world.authority).sync.push().stopped, None);
    assert_eq!(team.peer(world.hse_lead).pull(wp).stored, [flagged]);
    for key in [world.authority, world.hse_lead] {
        let fold = team.fold(key);
        assert!(fold.waiting.is_empty(), "{key}: nothing waits");
        assert!(fold.applied().any(|e| e == flagged) && fold.state.tender.as_ref().unwrap().critical, "{key}");
        let poisoned = fold.verdict(poison.meta.event_id).unwrap();
        assert_eq!(poisoned.standing, Standing::Final { batch: flagged }, "{key}");
        assert_eq!(poisoned.at, fold.verdict(flagged).unwrap().at, "{key}: its time is the closing spine event's");
    }
}

fn tender(world: &World) -> TenderCreated {
    TenderCreated {
        org_id: id(71),
        title: text("Gas Pipeline EPC, Lot 2"),
        buyer: None,
        reference_no: None,
        jurisdiction: None,
        sequencer: world.device(world.authority),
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
    let (creator, attacker, victim) =
        (team.peer(world.bid_manager), team.peer(world.finance_lead), team.peer(world.hse_lead));
    let wp = creator.sync.open_work_pack(&creator.actor(), tender(&world)).unwrap();
    let created = creation(creator, wp).meta.event_id;

    // The finance lead wins the HSE lead's slot before the creator delivers: a key of its
    // own, with no proof, a hash of its own, or the creation event's own hash, signed as itself.
    let own_key = ContentKey::first(wp, &SeededEntropy::new(77)).unwrap();
    let victim_public = victim.identity.public().unwrap();
    let the_creations = payload_hash(&creation(creator, wp).payload);
    for (seed, proof) in [(78, None), (79, Some(ContentHash::from_bytes([9; 32]))), (80, the_creations)] {
        let forged = grant::issue(
            &own_key,
            GrantTo::Device(&victim_public),
            &attacker.identity,
            proof,
            &SeededEntropy::new(seed),
        )
        .unwrap();
        let slot = dir.path().join(wp.to_string()).join(forged.name.as_str());
        transport.put(wp, &forged.name, &forged.bytes).unwrap();
        assert_eq!(creator.sync.push().stopped, None, "the creator's push treats the taken slot as delivered");

        let report = victim.pull(wp);
        assert_eq!(report.refused, vec![(forged.name.clone(), grant::GRANTER_NOT_ALLOWED)], "{proof:?}");
        assert_eq!(victim.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().map(|_| ()), None);
        assert!(!slot.exists(), "the victim sets aside a grant it cannot use, freeing its slot");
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

/// F7, the creation half, end to end: another key holder writes the creator's very creation
/// body, and so does the creator a second time. Each event is named by what it is and who
/// wrote it, so each opens a Work Pack of its own and none can stand in the first one's place.
#[test]
fn c_a_second_creation_event_opens_a_work_pack_of_its_own_never_the_first_ones() {
    let (_dir, transport) = shared_folder();
    let world = World::new();
    let team = team_on(world.clone(), &transport);
    let (creator, second) = (team.peer(world.bid_manager), team.peer(world.finance_lead));

    let wp = creator.sync.open_work_pack(&creator.actor(), tender(&world)).unwrap();
    let hijacked = TenderCreated { title: text("Hijacked"), ..tender(&world) };
    for pc in [second, creator] {
        let other = pc.sync.open_work_pack(&pc.actor(), hijacked.clone()).unwrap();
        assert_ne!(other, wp, "a second creation event names another Work Pack");
        assert!(
            pc.store.events(wp).unwrap().iter().all(|e| e.payload.body != EventBody::TenderCreated(hijacked.clone()))
        );
    }
    assert!(!second.holds_key(wp, 1), "no key of the first Work Pack is made elsewhere");

    assert_eq!(creator.sync.push().stopped, None);
    assert_eq!(second.pull(wp).refused, Vec::new());
    let fold = second.fold(wp);
    assert_eq!(fold.state.tender.as_ref().map(|t| t.title.as_str()), Some("Gas Pipeline EPC, Lot 2"));
    assert_eq!(fold.state.sections[&world.hse_section].owner_key_id, world.hse_lead);
}

fn later(pc: &Peer, ms: i64) -> UtcMillis {
    UtcMillis::new(pc.clock.now().get() + ms).unwrap()
}

/// F1 end to end. No modified client anywhere. The real `rotate_key` computes the cut-off.
#[test]
fn f1_end_to_end_rotating_out_a_pc_that_once_had_an_event_refused_keeps_the_tender_working_on_every_pc() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, authority, bid_manager, hse, finance) =
        (team.workpack_id(), world.authority, world.bid_manager, world.hse_lead, world.finance_lead);

    // Two key holders add the same file before they sync. The HSE lead's copy is a second later.
    team.set_clocks(later(team.peer(authority), 60_000));
    team.write(bid_manager, document(1, 200));
    team.peer(hse).clock.advance_ms(1_000);
    let duplicate = team.write(hse, document(2, 200));
    team.round(bid_manager);
    team.round(hse);
    for (key, peer) in &team.peers {
        let refused: Vec<_> = peer.fold(wp).rejected().map(|r| r.reason).collect();
        assert_eq!(refused, [kotev_domain::DomainError::DuplicateDocument], "{key}: one of the two copies");
        let _ = duplicate;
    }

    // The team works on.
    team.set_clocks(later(team.peer(authority), 60_000));
    let version = team.next_version(team.peer(hse), world.hse_section, 2);
    team.write(hse, version);
    team.round(hse);
    team.set_clocks(later(team.peer(authority), 60_000));
    let flagged = team.write(authority, flag(true));
    team.round(authority);
    team.set_clocks(later(team.peer(authority), 60_000));
    let version = team.next_version(team.peer(finance), world.finance_section, 3);
    team.write(finance, version);
    team.round(finance);
    let before = team.fold(authority);
    let hse_versions = before.state.sections[&world.hse_section].versions.len();
    assert!(before.waiting.is_empty() && before.applied().any(|e| e == flagged));

    // The HSE lead gets a new PC. The Authority signs the directory and rotates the old PC out.
    let old_pc = team.hand_over(hse, id(203));
    team.set_clocks(later(team.peer(authority), 60_000));
    let actor = team.peer(authority).actor();
    let rotated = team.peer(authority).sync.rotate_key(wp, &actor, [old_pc.device_id()].into()).unwrap();
    team.round(authority);

    for (key, peer) in &team.peers {
        let fold = peer.fold(wp);
        assert_eq!(fold.state.sections[&world.hse_section].versions.len(), hse_versions, "{key}");
        assert!(fold.waiting.is_empty() && fold.state.tender.as_ref().unwrap().key_epoch == 2, "{key}");
    }
    team.set_clocks(later(team.peer(authority), 60_000));
    let next = team.write(authority, flag(false));
    let after = team.fold(authority);
    assert!(after.applied().any(|e| e == rotated), "the rotation applies");
    assert_eq!(after.state.sections[&world.hse_section].versions.len(), hse_versions, "the removed PC's work stays");
    assert!(after.applied().any(|e| e == next), "the Authority's PC can still write");
}
