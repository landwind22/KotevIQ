#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Keys, devices and trust, end to end: real stores, real cryptography, and a shared folder
//! in a temporary directory. Each test is one of the stories the product promises.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use common::{Flaky, Peer, Team, scripted, shared_folder, team_on};
use kotev_app::AppError;
use kotev_app::ports::{
    AuditLog as _, EventNames as _, ObjectKind, ObjectName, PortError, PortErrorKind, PortResult, Transport,
    WorkPackStore as _,
};
use kotev_crypto::content_key::ContentKeyId;
use kotev_crypto::directory::{self, DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::{self, PinStore as _, RePin};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::{ContentKey, DeviceIdentity, KeyVault as _, Sha256Names, envelope, readable, rotation};
use kotev_domain::DomainError;
use kotev_domain::event::{
    CriticalFlagSet, Draft, EventBody, EventPayload, KeyEpochRotated, OutcomeRecorded, RULES_VERSION, ShredConfirmed,
    ShredReason, TenderShredRequested,
};
use kotev_domain::ids::{DeviceId, EventId, Salt, VersionId, WorkpackId};
use kotev_domain::org::Role;
use kotev_domain::state::TenderState;
use kotev_domain::tender::{DocKind, Outcome, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_sync::directory::RE_PINNED;
use kotev_sync::round::{SHRED_NOT_REQUESTED, SHRED_WAITS_FOR_PUSH};
use kotev_sync::{FolderTransport, PullReport};
use kotev_testkit::World;
use kotev_testkit::fixtures::id;
use tempfile::TempDir;

/// The scripted tender, written and synced by its key holders through a shared folder.
fn team_with_the_scripted_tender() -> (TempDir, Arc<FolderTransport>, Team) {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    (dir, transport, team)
}

fn later(team: &Team, seconds: i64) -> UtcMillis {
    UtcMillis::new(team.world.now.get() + seconds * 1_000).unwrap()
}

fn hse_version(team: &Team) -> VersionId {
    team.fold(team.world.authority).state.sections[&team.world.hse_section].versions.last().unwrap().version_id
}

fn stored_file(dir: &TempDir, team: &Team, name: &ObjectName) -> std::path::PathBuf {
    dir.path().join(team.workpack_id().to_string()).join(name.as_str())
}

fn refusals(report: &PullReport) -> Vec<(ObjectName, kotev_app::ports::PortError)> {
    report.refused.clone()
}

#[test]
fn uc_06_a_pc_with_only_its_identity_and_a_directory_takes_the_first_key_by_grant_and_reaches_the_creators_state() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    let (creator, newcomer) = (team.peer(world.bid_manager), team.peer(world.hse_lead));
    for event in &world.events[..4] {
        let author = team.peer(event.payload.author_key_id);
        author.pull(team.workpack_id());
        team.set_clocks(event.payload.written_at);
        team.write(author.key_id, event.payload.body.clone());
        assert_eq!(author.sync.push().stopped, None);
    }
    assert!(creator.holds_key(team.workpack_id(), 1), "the creator made the first key");
    assert!(!newcomer.holds_key(team.workpack_id(), 1));
    assert_eq!(
        newcomer.fold(team.workpack_id()).applied().collect::<Vec<_>>(),
        Vec::<EventId>::new(),
        "it has never seen this Work Pack"
    );

    let report = newcomer.pull(team.workpack_id());

    assert_eq!((report.stored.len(), report.refused.len(), report.waiting.len()), (4, 0, 0), "{report:?}");
    assert!(newcomer.holds_key(team.workpack_id(), 1));
    assert_eq!(newcomer.fold(team.workpack_id()).state, team.fold(world.authority).state);
    assert_eq!(newcomer.fold(team.workpack_id()).state.tender.unwrap().status, TenderStatus::Open);

    // The key came in a grant the creator signed, for every active PC. The Authority's PC has read the creation, and
    // made the one of the recovery slot again itself (ADR-0085).
    let listed = transport.list(team.workpack_id()).unwrap();
    let mut slots: Vec<_> =
        team.peers.values().map(|pc| (ObjectName::key_grant(1, pc.device_id()), creator.device_id())).collect();
    slots.push((ObjectName::recovery_grant(1), team.peer(world.authority).device_id()));
    for (slot, granted_by) in &slots {
        assert!(listed.contains(slot), "{}", slot.as_str());
        let meta = grant::verify(
            &fs::read(stored_file(&dir, &team, slot)).unwrap(),
            slot,
            team.workpack_id(),
            &newcomer.org.current().unwrap(),
        );
        assert_eq!(meta.map(|meta| meta.granted_by), Ok(*granted_by));
    }
}

#[test]
fn an_event_waits_for_its_epoch_key_and_opens_once_the_grant_arrives() {
    let (dir, transport) = shared_folder();
    let mut script = World::new();
    script.create_tender();
    let team = team_on(script.clone(), &transport);
    let created = team.write(script.bid_manager, script.events[0].payload.body.clone());
    assert_eq!(team.peer(script.bid_manager).sync.push().stopped, None);
    let hse = team.peer(script.hse_lead);
    // The grant for this PC has not reached the folder yet.
    let mine = stored_file(&dir, &team, &ObjectName::key_grant(1, hse.device_id()));
    let held_back = fs::read(&mine).unwrap();
    fs::remove_file(&mine).unwrap();

    let waiting = hse.pull(team.workpack_id());
    assert!(waiting.refused.is_empty(), "a missing key is not corruption: {waiting:?}");
    assert_eq!(waiting.stored, Vec::new());
    assert_eq!(waiting.waiting, vec![(ObjectName::event(created), envelope::UNKNOWN_EPOCH)]);

    fs::write(&mine, held_back).unwrap();
    assert_eq!(hse.pull(team.workpack_id()).stored, vec![created]);
}

#[test]
fn uc_16_a_successor_pc_reads_the_whole_history_and_the_replaced_pc_is_cut_off_from_the_new_epoch() {
    let (_dir, _transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority, hse) = (team.workpack_id(), team.world.authority, team.world.hse_lead);
    let written_on_the_old_pc = hse_version(&team);
    let history = team.fold(authority).applied().count();

    // The Authority signs a new directory: old PC inactive, successor active, higher serial.
    let old_pc = team.hand_over(hse, id(203));
    assert_eq!(team.peer(authority).org.current().unwrap().serial(), 2);
    let rotated = team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), [old_pc.device_id()].into());
    let rotated = rotated.unwrap();
    let pulled = team.round(authority);

    // The successor reads everything, including what was written on the PC it replaces.
    let successor = team.peer(hse);
    assert!(successor.holds_key(wp, 1) && successor.holds_key(wp, 2));
    assert_eq!(pulled[&hse].stored.len(), history + 1);
    assert!(pulled[&hse].refused.is_empty() && pulled[&hse].waiting.is_empty(), "{:?}", pulled[&hse]);
    assert_eq!(successor.fold(wp).state, team.fold(authority).state);
    assert_eq!(successor.fold(wp).rejected().count(), 0, "the old PC's events replay in full");
    assert_eq!(
        successor.files.draft(team.workpack_id(), written_on_the_old_pc),
        team.peer(authority).files.draft(team.workpack_id(), written_on_the_old_pc)
    );
    assert!(successor.files.draft(team.workpack_id(), written_on_the_old_pc).is_some());
    // Every other PC learned of the successor from the Work Pack, with no manual step.
    assert_eq!(team.peer(team.world.bid_manager).org.current().unwrap().serial(), 2);

    // The old PC, still offline, publishes once more under the key it holds.
    old_pc.clock.set(later(&team, 3_600));
    let late = team.write_on(&old_pc, team.next_version(&old_pc, team.world.hse_section, 1));
    assert_eq!(old_pc.sync.push().stopped, None);
    // The successor publishes on the same key, in the new epoch.
    team.set_clocks(later(&team, 7_200));
    let published = team.write(hse, team.next_version(successor, team.world.hse_section, 2));
    let after = team.round(hse);
    successor.pull(wp);

    for (key, peer) in &team.peers {
        let fold = peer.fold(wp);
        assert_eq!(fold.removed, BTreeSet::from([late]), "{key}: only the removed PC's later event");
        assert_eq!(fold.rejected().count(), 0, "{key}");
        assert!(fold.applied().any(|e| e == published) && fold.applied().any(|e| e == rotated), "{key}");
        assert_eq!(fold.applied().count(), history + 2, "{key}: everything it wrote before its removal stays applied");
        assert_eq!(fold.state, team.fold(authority).state, "{key}");
    }
    assert!(after[&authority].stored.contains(&late), "every PC holds it, and it changes nothing");
    let versions = &team.fold(authority).state.sections[&team.world.hse_section].versions;
    assert_eq!(versions.len(), 2, "one from the old PC, one from its successor");

    // The old PC gets no key of the new epoch, so it cannot open what was written in it.
    let cut_off = old_pc.pull(wp);
    assert!(!old_pc.holds_key(wp, 2));
    assert_eq!(cut_off.waiting, vec![(ObjectName::event(published), envelope::UNKNOWN_EPOCH)]);
    assert!(!old_pc.fold(wp).applied().any(|e| e == published));
    let listed = team.peer(authority).sync.transport.list(wp).unwrap();
    assert!(!listed.contains(&ObjectName::key_grant(2, old_pc.device_id())));
    let again = team.next_version(&old_pc, team.world.hse_section, 3);
    let refused_locally = old_pc.service.execute(wp, &old_pc.actor(), again);
    assert_eq!(refused_locally, Err(AppError::Domain(DomainError::NotAllowed)), "once it has seen its removal");
}

fn flag(critical: bool) -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical })
}

#[test]
fn e_07_a_rotation_is_refused_while_the_directory_still_lists_the_removed_pc_as_active() {
    let (_dir, _transport, team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.peer(team.world.authority));
    let finance_pc = team.peer(team.world.finance_lead).device_id();

    let too_early = authority.sync.rotate_key(wp, &authority.actor(), [finance_pc].into());
    assert_eq!(too_early, Err(AppError::Port(rotation::REMOVED_DEVICE_ACTIVE)));
    // A key holder who is not the Authority cannot rotate, and no key is left behind in the next epoch.
    let bid_manager = team.peer(team.world.bid_manager);
    let not_allowed = bid_manager.sync.rotate_key(wp, &bid_manager.actor(), BTreeSet::new());
    assert_eq!(not_allowed, Err(AppError::Domain(DomainError::NotAllowed)));
    assert!(!bid_manager.holds_key(wp, 2) && !authority.holds_key(wp, 2));
    assert_eq!(authority.queued(), Vec::new());
}

#[test]
fn e_07_a_revoked_pc_gets_no_key_of_the_new_epoch_and_a_later_key_from_anyone_but_the_authority_is_refused() {
    let (_dir, transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority, bid_manager, hse, finance) = (
        team.workpack_id(),
        team.world.authority,
        team.world.bid_manager,
        team.world.hse_lead,
        team.world.finance_lead,
    );
    let finance_pc = team.peer(finance).device_id();
    team.deactivate(finance_pc);
    team.sign_directory();
    team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), [finance_pc].into()).unwrap();
    assert_eq!(team.peer(authority).sync.push().stopped, None);

    // The Bid Manager, an active member, seals a key of its own making for epoch 3 to the HSE lead.
    let forged_key = ContentKey::from_keystore_bytes(ContentKeyId { workpack_id: wp, epoch: 3 }, &[7; 32]);
    let hse_public = team.peer(hse).identity.public().unwrap();
    let forged = grant::issue(
        &forged_key,
        GrantTo::Device(&hse_public),
        &team.peer(bid_manager).identity,
        None,
        team.entropy.as_ref(),
    );
    let forged = forged.unwrap();
    transport.put(wp, &forged.name, &forged.bytes).unwrap();

    let report = team.peer(hse).pull(wp);
    assert_eq!(refusals(&report), vec![(forged.name, grant::GRANTER_NOT_ALLOWED)]);
    assert!(team.peer(hse).holds_key(wp, 2), "the Authority's grant of the rotated key is taken");
    assert!(!team.peer(hse).holds_key(wp, 3), "the forged key never reaches the vault");

    let removed = team.peer(finance).pull(wp);
    assert!(removed.refused.is_empty(), "{removed:?}");
    assert!(!team.peer(finance).holds_key(wp, 2));
    assert_eq!(team.peer(finance).org.current().unwrap().serial(), 2, "it learns that it is inactive");
    team.set_clocks(later(&team, 60));
    let added = team.write(authority, flag(true));
    assert_eq!(team.peer(authority).sync.push().stopped, None);
    assert_eq!(team.peer(finance).pull(wp).waiting, vec![(ObjectName::event(added), envelope::UNKNOWN_EPOCH)]);
    assert_eq!(team.peer(bid_manager).pull(wp).stored.len(), 2, "a remaining PC reads the new epoch");
}

#[test]
fn c_10_a_rotation_event_from_anyone_but_the_authority_is_stored_refused_and_moves_no_epoch() {
    let (_dir, transport, team) = team_with_the_scripted_tender();
    let (wp, bid_manager) = (team.workpack_id(), team.peer(team.world.bid_manager));
    let fold = bid_manager.fold(wp);
    let now = later(&team, 60);
    let forged = Sha256Names.name(Draft {
        workpack_id: wp,
        key_epoch: 1,
        device_id: bid_manager.device_id(),
        payload: EventPayload {
            rules: RULES_VERSION,
            salt: Salt::from_bytes([8; 16]),
            author_key_id: bid_manager.key_id,
            office: Role::BidManager,
            own_prev: None,
            after: fold.heads.iter().copied().collect(),
            written_at: now,
            order: Vec::new(),
            key_commitment: None,
            body: EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: 2, removed: BTreeSet::new() }),
        },
    });
    let key = bid_manager.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let sealed = envelope::seal(&forged, &key, &bid_manager.identity, team.entropy.as_ref()).unwrap();
    transport.put(wp, &ObjectName::event(forged.meta.event_id), &sealed).unwrap();

    let hse = team.peer(team.world.hse_lead);
    let report = hse.pull(wp);
    assert_eq!(report.stored, vec![forged.meta.event_id]);
    assert_eq!(report.rejected.iter().map(|r| r.reason.clone()).collect::<Vec<_>>(), vec![DomainError::NotAllowed]);
    assert_eq!(hse.fold(wp).state.tender.unwrap().key_epoch, 1);
}

#[test]
fn adr_0016_a_team_pc_pinned_at_serial_1_learns_of_a_successors_pc_through_a_pull_and_can_then_open_its_events() {
    let (_dir, _transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority, bid_manager, hse) =
        (team.workpack_id(), team.world.authority, team.world.bid_manager, team.world.hse_lead);
    team.hand_over(hse, id(203));
    // No rotation here: the Authority grants the key in use to the PC it added.
    team.peer(authority).sync.deliver_keys(wp, 1).unwrap();
    let successor = team.peer(hse);
    assert_eq!(successor.pull(wp).refused, Vec::new());
    team.set_clocks(later(&team, 60));
    let published = team.write(hse, team.next_version(successor, team.world.hse_section, 1));
    assert_eq!(successor.sync.push().stopped, None);

    let team_pc = team.peer(bid_manager);
    assert_eq!(team_pc.org.current().unwrap().serial(), 1);
    assert!(!team_pc.org.current().unwrap().entries().iter().any(|e| e.device.device_id == successor.device_id()));

    let report = team_pc.pull(wp);

    assert_eq!(team_pc.org.current().unwrap().serial(), 2, "taken from the Work Pack");
    assert_eq!((report.stored.clone(), report.refused.len(), report.waiting.len()), (vec![published], 0, 0));
    assert!(team_pc.fold(wp).applied().any(|e| e == published));
    assert_eq!(team_pc.store.pinned().unwrap().unwrap().serial, 2, "and kept across a restart");
}

/// A host with its own key pair, and a directory in which it is the Authority and a member.
/// The team's Authority PC stays listed, inactive, since a listed entry never changes.
fn host_directory(team: &Team, serial: u64) -> (DeviceIdentity, Vec<u8>) {
    let host = DeviceIdentity::generate(id(666), team.entropy.as_ref()).unwrap();
    let mut listed = team.listed.clone();
    listed.serial = serial;
    for entry in listed.devices.iter_mut().filter(|entry| entry.role == Role::Authority) {
        entry.status = DeviceStatus::Inactive;
    }
    listed.devices.push(DirectoryEntry {
        device: host.public().unwrap(),
        key_id: team.world.authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    let signed = directory::sign(&listed, &host, kotev_domain::org::Package::Core).unwrap();
    (host, signed)
}

#[test]
fn adr_0016_a_directory_signed_by_any_other_key_is_refused_and_reported_while_the_rest_of_the_pull_proceeds() {
    let (_dir, transport, team) = team_with_the_scripted_tender();
    let (wp, authority, hse) = (team.workpack_id(), team.world.authority, team.world.hse_lead);
    // The host adds a device of its own in a directory with a higher serial, and with that
    // device signs an event and a grant of a key it made up.
    let (host, forged) = host_directory(&team, 9);
    transport.put(wp, &ObjectName::directory(9), &forged).unwrap();
    let host_key = ContentKey::from_keystore_bytes(ContentKeyId { workpack_id: wp, epoch: 5 }, &[9; 32]);
    let hse_public = team.peer(hse).identity.public().unwrap();
    let host_grant = grant::issue(&host_key, GrantTo::Device(&hse_public), &host, None, team.entropy.as_ref()).unwrap();
    transport.put(wp, &host_grant.name, &host_grant.bytes).unwrap();
    team.set_clocks(later(&team, 60));
    let genuine = team.write(authority, flag(true));
    assert_eq!(team.peer(authority).sync.push().stopped, None);

    let report = team.peer(hse).pull(wp);

    assert_eq!(refusals(&report), vec![(ObjectName::directory(9), directory::BAD_SIGNATURE)]);
    assert_eq!(report.waiting, vec![(host_grant.name.clone(), grant::UNKNOWN_GRANTER)], "the host's device is unknown");
    assert_eq!(report.stored, vec![genuine], "the rest of the pull proceeds");
    assert_eq!(team.peer(hse).org.current().unwrap().serial(), 1, "never adopted");
    assert!(!team.peer(hse).holds_key(wp, 5));

    // The next key goes to the devices of the directory the Authority signed, and to nobody else.
    team.peer(authority).pull(wp);
    team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), BTreeSet::new()).unwrap();
    assert_eq!(team.peer(authority).sync.push().stopped, None);
    let granted: BTreeSet<DeviceId> = transport
        .list(wp)
        .unwrap()
        .iter()
        .filter_map(|name| match name.kind() {
            Some(ObjectKind::KeyGrant { epoch: 2, device_id }) => Some(device_id),
            _ => None,
        })
        .collect();
    let members: BTreeSet<DeviceId> = team.peers.values().map(Peer::device_id).collect();
    assert_eq!(granted, members, "the host's device is granted nothing");
}

#[test]
fn adr_0016_an_older_directory_served_again_is_refused_and_the_revoked_pc_stays_out() {
    let (dir, transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority, bid_manager, finance) =
        (team.workpack_id(), team.world.authority, team.world.bid_manager, team.world.finance_lead);
    let first = team.signed.clone();
    let finance_pc = team.peer(finance).device_id();
    team.deactivate(finance_pc);
    team.sign_directory();
    team.peer(authority).pull(wp);
    assert_eq!(team.peer(bid_manager).pull(wp).refused, Vec::new());
    assert_eq!(team.peer(bid_manager).org.current().unwrap().serial(), 2);

    // The host serves the first directory again, in which the revoked PC is still active,
    // under a name that claims a newer serial.
    assert_eq!(fs::read(stored_file(&dir, &team, &ObjectName::directory(1))).unwrap(), first);
    transport.put(wp, &ObjectName::directory(3), &first).unwrap();

    for key in [authority, bid_manager] {
        let report = team.peer(key).pull(wp);
        assert_eq!(refusals(&report), vec![(ObjectName::directory(3), directory::ROLLED_BACK)], "{key}");
        let current = team.peer(key).org.current().unwrap();
        assert_eq!((current.serial(), current.is_active(finance_pc)), (2, false), "{key}");
    }
    team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), [finance_pc].into()).unwrap();
    assert_eq!(team.peer(authority).sync.push().stopped, None);
    assert!(!transport.list(wp).unwrap().contains(&ObjectName::key_grant(2, finance_pc)));
}

#[test]
fn adr_0015_enrolment_with_a_wrong_fingerprint_refuses_and_pins_nothing() {
    let (_dir, transport) = shared_folder();
    let mut team = team_on(World::new(), &transport);
    let hse = team.world.hse_lead;
    let new_pc = team.new_pc(hse, id(302));
    team.deactivate(team.peer(hse).device_id());
    team.listed.devices.push(DirectoryEntry {
        device: new_pc.identity.public().unwrap(),
        key_id: hse,
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    team.sign_directory();
    let (_, host_signed) = host_directory(&team, 1);

    // The host's directory with the code the real Authority read out.
    let swapped = new_pc.org.enrol(&host_signed, &team.authority_code(), RePin::Refuse);
    assert_eq!(swapped, Err(enrolment::CODE_MISMATCH));
    // The real directory with a code typed wrongly, and with another key's code.
    let mut slip = team.authority_code();
    slip.replace_range(0..1, if slip.starts_with('7') { "8" } else { "7" });
    assert_eq!(new_pc.org.enrol(&team.signed, &slip, RePin::Refuse), Err(readable::CODE_CHECKSUM));
    let host_code = directory::claimed_authority(&host_signed).unwrap().fingerprint_code();
    assert_eq!(new_pc.org.enrol(&team.signed, &host_code, RePin::Refuse), Err(enrolment::CODE_MISMATCH));

    assert_eq!(new_pc.store.pinned(), Ok(None), "nothing is pinned");
    assert_eq!(new_pc.org.current(), Err(enrolment::NOT_ENROLLED));
    assert_eq!(new_pc.sync.pull(team.workpack_id()), Err(AppError::Port(enrolment::NOT_ENROLLED)));

    let enrolled = new_pc.org.enrol(&team.signed, &team.authority_code().to_lowercase(), RePin::Refuse).unwrap();
    assert_eq!(enrolled.serial(), team.listed.serial);
    assert_eq!(
        new_pc.store.pinned().unwrap().map(|pin| pin.authority),
        directory::claimed_authority(&team.signed).ok()
    );
}

#[test]
fn adr_0015_re_enrolment_without_the_explicit_confirmation_refuses_and_with_it_is_written_to_the_audit_log() {
    let (_dir, transport) = shared_folder();
    let team = team_on(World::new(), &transport);
    let pc = team.peer(team.world.hse_lead);
    let before = pc.store.pinned().unwrap().unwrap();
    // A directory under another Authority key, with that key's own code, as after the
    // Authority's PC was replaced. It lists this PC.
    let (_, replacement) = host_directory(&team, 2);
    let code = directory::claimed_authority(&replacement).unwrap().fingerprint_code();

    assert_eq!(pc.org.enrol(&replacement, &code, RePin::Refuse), Err(enrolment::ALREADY_PINNED));
    assert_eq!(pc.store.pinned(), Ok(Some(before.clone())), "the pin is untouched");
    assert_eq!(pc.store.records().unwrap().len(), 0);

    let re_pinned = pc.org.enrol(&replacement, &code, RePin::Confirmed).unwrap();
    assert_eq!(re_pinned.serial(), 2);
    let now = pc.store.pinned().unwrap().unwrap();
    assert_ne!(now.authority, before.authority);
    let log = pc.store.records().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].entry.event_type.as_str(), RE_PINNED);
    assert_eq!(log[0].entry.actor_key_id, team.world.hse_lead);
    assert_eq!(log[0].entry.object_id.as_deref(), Some(code.as_str()), "the new key's code");
}

/// The connection fails after the first key, so the event that names the second one is still missing. The next try finds
/// the first key in place and has to go on from there.
#[test]
fn uc_13_a_second_try_at_the_recovery_goes_on_where_the_first_one_stopped() {
    let (dir, _transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.world.authority);
    let rotated = team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), BTreeSet::new()).unwrap();
    team.round(authority);
    let granted_under = team.peer(authority).org.current().unwrap();
    let new_pc = successor_of_the_lost_authority(&mut team);
    let recovery = RecoveryKey::recover(&team.kit[0], &team.kit[1], &team.recovery_fingerprint).unwrap();
    let recover = || new_pc.sync.recover_keys(wp, &recovery, &granted_under).unwrap();

    let names_the_key = stored_file(&dir, &team, &ObjectName::event(rotated));
    let away = dir.path().join("away");
    fs::rename(&names_the_key, &away).unwrap();
    assert_eq!(recover().epochs, vec![1]);
    fs::rename(&away, &names_the_key).unwrap();
    let again = recover();
    assert_eq!((again.epochs, again.refused), (vec![1, 2], Vec::new()));
}

/// The Authority's PC is lost. Its new PC signs the next directory and holds no key yet.
fn successor_of_the_lost_authority(team: &mut Team) -> common::Peer {
    let authority = team.world.authority;
    let lost = team.peers.remove(&authority).unwrap();
    let new_pc = team.new_pc(authority, id(301));
    team.deactivate(lost.device_id());
    team.listed.devices.push(DirectoryEntry {
        device: new_pc.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    team.listed.serial += 1;
    team.signed = directory::sign(&team.listed, &new_pc.identity, kotev_domain::org::Package::Core).unwrap();
    team.enrol(&new_pc);
    new_pc
}

/// A team PC hands a later key to the Authority's new PC (ADR-0053). That PC can then hold the key by the time it looks
/// again at the grant for the kit, which it refused while it could not read the event that names the key.
#[test]
fn uc_13_a_key_that_a_team_pc_granted_during_the_recovery_is_not_reported_as_refused() {
    let (_dir, _transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority, bid_manager) = (team.workpack_id(), team.world.authority, team.world.bid_manager);
    team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), BTreeSet::new()).unwrap();
    team.round(authority);
    let granted_under = team.peer(authority).org.current().unwrap();
    let new_pc = successor_of_the_lost_authority(&mut team);
    let peer = team.peer(bid_manager);
    peer.org.enrol(&team.signed, &team.authority_code(), RePin::Confirmed).unwrap();
    peer.pull(wp);

    let recovery = RecoveryKey::recover(&team.kit[0], &team.kit[1], &team.recovery_fingerprint).unwrap();
    let recovered = new_pc.sync.recover_keys(wp, &recovery, &granted_under).unwrap();
    assert_eq!((recovered.epochs, recovered.refused), (vec![1, 2], Vec::new()));
}

#[test]
fn uc_13_two_shares_of_the_recovery_kit_reopen_every_epoch_of_a_tender_on_a_new_authority_pc() {
    let (_dir, transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority, bid_manager, finance) =
        (team.workpack_id(), team.world.authority, team.world.bid_manager, team.world.finance_lead);
    // The tender has two epochs: the finance lead was revoked before the Authority's PC was lost.
    let finance_pc = team.peer(finance).device_id();
    team.deactivate(finance_pc);
    team.sign_directory();
    team.peer(authority).sync.rotate_key(wp, &team.peer(authority).actor(), [finance_pc].into()).unwrap();
    team.round(authority);
    team.set_clocks(later(&team, 60));
    team.write(bid_manager, EventBody::DocumentAdded(document()));
    team.round(bid_manager);
    let expected = team.fold(bid_manager).state;
    let version = hse_version(&team);

    // The Authority's PC is lost. Its last directory is still in the Work Pack, and a team
    // PC still holds the Authority key it was signed with.
    let lost = team.peers.remove(&authority).unwrap();
    let old_key = team.peer(bid_manager).store.pinned().unwrap().unwrap().authority;
    let last_signed = transport.get(wp, &ObjectName::directory(2)).unwrap();
    let old_directory = directory::verify(&last_signed, &old_key, 0).unwrap();

    // A new PC for the Authority key: a new identity, and a directory it signs itself.
    let new_pc = team.new_pc(authority, id(301));
    team.deactivate(lost.device_id());
    team.listed.devices.push(DirectoryEntry {
        device: new_pc.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    team.listed.serial += 1;
    team.signed = directory::sign(&team.listed, &new_pc.identity, kotev_domain::org::Package::Core).unwrap();
    team.enrol(&new_pc);
    assert_eq!(new_pc.pull(wp).stored, Vec::new(), "without a key nothing opens");

    // One share is not enough, and two rebuild the key.
    let wrong_pair = RecoveryKey::recover(&team.kit[0], &team.kit[0], &team.recovery_fingerprint);
    assert!(wrong_pair.is_err());
    let recovery = RecoveryKey::recover(&team.kit[0], &team.kit[2], &team.recovery_fingerprint).unwrap();
    // A team member has put a key of its own making into the recovery slot of a later epoch.
    let made_up = ContentKey::from_keystore_bytes(ContentKeyId { workpack_id: wp, epoch: 9 }, &[9; 32]);
    let slot = recovery.public().unwrap();
    let forged =
        grant::issue(&made_up, GrantTo::Recovery(&slot), &team.peer(bid_manager).identity, None, team.entropy.as_ref())
            .unwrap();
    transport.put(wp, &forged.name, &forged.bytes).unwrap();

    let recovered = new_pc.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    assert_eq!(recovered.epochs, vec![1, 2]);
    assert_eq!(
        recovered.refused,
        vec![(forged.name, grant::GRANTER_NOT_ALLOWED)],
        "only the Authority grants a later epoch"
    );
    assert!(!new_pc.holds_key(wp, 9));
    // A recovery key from another kit opens nothing.
    let another = RecoveryKey::generate(team.entropy.as_ref()).unwrap();
    let empty_pc = team.new_pc(authority, id(302));
    // The new PC has made the recovery grants anew, so its own directory is the one that lists their maker.
    let nothing = empty_pc.sync.recover_keys(wp, &another, &new_pc.org.current().unwrap()).unwrap();
    assert_eq!(nothing.epochs, Vec::<u32>::new());
    assert_eq!(nothing.refused.iter().map(|(_, error)| *error).collect::<Vec<_>>(), vec![grant::SEALED_KEY; 3]);
    assert!(!empty_pc.holds_key(wp, 1));

    let report = new_pc.pull(wp);
    assert!(report.refused.is_empty() && report.waiting.is_empty(), "{report:?}");
    assert_eq!(new_pc.fold(wp).state, expected, "the tender's events decrypt on the new PC");
    assert_eq!(new_pc.fold(wp).rejected().count(), 0);
    assert_eq!(
        new_pc.files.draft(team.workpack_id(), version),
        team.peer(bid_manager).files.draft(team.workpack_id(), version)
    );
    assert!(new_pc.files.draft(team.workpack_id(), version).is_some(), "and so do its section files");

    // The team re-pins the new Authority key, and the new PC rotates the lost one out.
    let code = team.authority_code();
    for key in [bid_manager, team.world.hse_lead] {
        let peer = team.peer(key);
        assert_eq!(
            peer.pull(wp).refused,
            vec![(ObjectName::directory(3), directory::BAD_SIGNATURE)],
            "until it re-pins"
        );
        assert_eq!(peer.org.enrol(&team.signed, &code, RePin::Refuse), Err(enrolment::ALREADY_PINNED));
        peer.org.enrol(&team.signed, &code, RePin::Confirmed).unwrap();
    }
    // The lost PC is still the sequencer, so the new PC's rotation is an ordinary event and is
    // refused. It takes over first, with a take-over the recovery key attests: `succession.rs`.
    let refused = new_pc.sync.rotate_key(wp, &new_pc.actor(), [lost.device_id()].into());
    assert_eq!(refused, Err(AppError::Domain(DomainError::NotSequencer)));
    assert!(!new_pc.holds_key(wp, 3), "the key of a refused rotation is dropped again");
    let team_pc = team.peer(bid_manager);
    assert_eq!(team_pc.fold(wp).state.tender.unwrap().key_epoch, 2);
    assert_eq!(team_pc.fold(wp).state.removed_devices, BTreeSet::from([finance_pc]));
}

fn document() -> kotev_domain::event::DocumentAdded {
    kotev_domain::event::DocumentAdded {
        doc_id: id(7_100_000),
        file_name: kotev_testkit::fixtures::text("Clarification 1.pdf"),
        sha256: kotev_testkit::fixtures::sha(77),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: kotev_domain::tender::ReadabilityReport::default(),
    }
}

#[test]
fn fr_23_fr_88_after_a_shred_a_pull_cannot_decrypt_the_work_pack_and_the_pc_holds_no_key_event_or_draft_of_it() {
    let (dir, _transport, team) = team_with_the_scripted_tender();
    let (wp, authority, hse) = (team.workpack_id(), team.peer(team.world.authority), team.peer(team.world.hse_lead));
    assert_eq!(authority.sync.shred(wp), Err(AppError::Port(SHRED_NOT_REQUESTED)), "an open tender keeps its key");
    let version = hse_version(&team);
    let holds_nothing = |pc: &Peer| {
        assert_eq!(pc.store.events(wp).unwrap(), Vec::new(), "no event of the tender is left to fold");
        assert_eq!(pc.fold(wp).state, TenderState::default(), "so no title and no requirement can be read back");
        assert_eq!(pc.files.draft(team.workpack_id(), version), None, "nor a section draft");
        assert!(!pc.holds_key(wp, 1), "the vault holds no key for the tender");
        assert!(pc.store.shredded(wp).unwrap().is_some(), "only the tombstone");
    };

    team.set_clocks(later(&team, 60));
    let withdrawn = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    team.write(team.world.authority, EventBody::OutcomeRecorded(withdrawn));
    team.set_clocks(later(&team, 120));
    let shred = TenderShredRequested { reason: ShredReason::RetentionReached };
    let request = team.write(team.world.authority, EventBody::TenderShredRequested(shred));
    assert_eq!(authority.sync.shred(wp), Err(AppError::Port(SHRED_NOT_REQUESTED)), "a request alone shreds nothing");
    assert_eq!(authority.sync.push().stopped, None);

    let bid_manager = team.peer(team.world.bid_manager);
    bid_manager.pull(wp);
    team.set_clocks(later(&team, 180));
    let confirmed = team.write(team.world.bid_manager, EventBody::ShredConfirmed(ShredConfirmed { request }));
    // The confirmation is sealed under the tender's key, so it has to leave first.
    assert_eq!(bid_manager.sync.shred(wp), Err(AppError::Port(SHRED_WAITS_FOR_PUSH)));
    assert_eq!(bid_manager.sync.push().stopped, None);
    assert!(hse.holds_key(wp, 1) && hse.files.draft(team.workpack_id(), version).is_some());
    assert!(hse.pull(wp).stored.contains(&confirmed));
    assert_eq!(hse.sync.shred(wp), Ok(()));
    assert_eq!(hse.sync.shred(wp), Ok(()), "running it again is safe");
    holds_nothing(hse);

    // The grants are still in the folder. A pull does not take the key back.
    assert!(stored_file(&dir, &team, &ObjectName::key_grant(1, hse.device_id())).is_file());
    assert_eq!(hse.pull(wp), PullReport::default());
    holds_nothing(hse);
    let written_after = hse.service.execute(wp, &hse.actor(), flag(true));
    assert_eq!(written_after, Err(AppError::Domain(DomainError::Shredded)), "and nothing is written to it again");
    let envelope_bytes = fs::read(stored_file(&dir, &team, &ObjectName::event(confirmed))).unwrap();
    let directory = hse.org.current().unwrap();
    assert_eq!(
        envelope::open(&envelope_bytes, wp, confirmed, &directory, hse.store.as_ref()),
        Err(envelope::UNKNOWN_EPOCH),
        "nothing of the Work Pack decrypts on this PC"
    );

    // Every other PC removes the tender in the commit that makes the set shred.
    assert!(authority.holds_key(wp, 1) && authority.files.draft(team.workpack_id(), version).is_some());
    assert!(!authority.fold(wp).state.requirements.is_empty());
    let report = authority.pull(wp);
    assert!(report.stored.contains(&confirmed));
    holds_nothing(authority);
    assert_eq!(authority.pull(wp), PullReport::default());
    holds_nothing(authority);

    // A shredded tender is never fetched again, so no grant can be read back even for a
    // moment: with the Work Pack gone, a pull still returns at once.
    dir.close().unwrap();
    assert_eq!(authority.sync.pull(wp), Ok(PullReport::default()));
    assert_eq!(hse.sync.pull(wp), Ok(PullReport::default()));
}

/// The fold does not count a rotation that waits for an event before it, and still that rotation can say which key of its
/// epoch is the right one. So no recovery grant is replaced until it counts, also at the pulls after the first.
#[test]
fn adr_0085_a_rotation_that_waits_for_another_event_may_name_the_right_key() {
    let (dir, _transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority, hse) = (team.workpack_id(), team.world.authority, team.world.hse_lead);
    team.round(authority);
    let old_pc = team.hand_over(hse, id(203));
    let before = team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    let peer = team.peer(authority);
    peer.sync.rotate_key(wp, &peer.actor(), [old_pc.device_id()].into()).unwrap();
    assert_eq!(peer.sync.push().stopped, None);
    let late = stored_file(&dir, &team, &ObjectName::event(before));
    let held_back = fs::read(&late).unwrap();
    fs::remove_file(&late).unwrap();

    let bid_manager = team.peer(team.world.bid_manager);
    for _ in 0..2 {
        let report = bid_manager.pull(wp);
        assert!(report.waiting.is_empty() && report.failed.is_empty(), "{report:?}");
        assert_eq!(bid_manager.sync.may_lack_a_rotation(wp, &report), Ok(true));
    }
    fs::write(&late, held_back).unwrap();
    let report = bid_manager.pull(wp);
    assert_eq!(bid_manager.sync.may_lack_a_rotation(wp, &report), Ok(false));
}

/// A transport may leave an object that changed under it, and says nothing of it. The tender stays on the list then.
#[test]
fn adr_0086_a_sealed_key_that_is_still_there_is_not_reported_as_gone() {
    let (_dir, transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.world.authority);
    let stubborn = Arc::new(Flaky::new(FolderTransport::clone(&transport)));
    stubborn.keeps_all.store(true, Ordering::SeqCst);
    let peer = team.peers.get_mut(&authority).unwrap();
    peer.sync.transport = stubborn.clone();
    assert_eq!(peer.sync.destroy_grants(wp, true), Ok(false));
    stubborn.keeps_all.store(false, Ordering::SeqCst);
    assert_eq!(peer.sync.destroy_grants(wp, true), Ok(true));
}

/// What this PC should have taken out and could not is told, and it takes out the others all the same.
#[test]
fn adr_0086_a_sealed_key_that_this_pc_cannot_take_out_is_reported() {
    let (_dir, transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.world.authority);
    let folder = Arc::new(Flaky::new(FolderTransport::clone(&transport)));
    let of_the_kit = ObjectName::recovery_grant(1);
    let held_open = PortError::new(PortErrorKind::Denied, "another program holds this file open");
    *folder.refused_reads.lock().unwrap() = Some((of_the_kit.clone(), held_open));
    let peer = team.peers.get_mut(&authority).unwrap();
    peer.sync.transport = folder.clone();
    assert_eq!(peer.sync.destroy_grants(wp, true), Err(held_open));
    let mut keys = transport.list(wp).unwrap();
    keys.retain(|name| matches!(name.kind(), Some(ObjectKind::KeyGrant { .. } | ObjectKind::RecoveryGrant { .. })));
    assert_eq!(keys, vec![of_the_kit.clone()]);

    // Another PC of the Authority took it out in the meantime.
    let seen = transport.get(wp, &of_the_kit).unwrap();
    transport.destroy(wp, &of_the_kit, &seen).unwrap();
    assert_eq!(peer.sync.destroy_grants(wp, true), Ok(true));
}

/// Two keys can claim one epoch, and this PC can have the other one. What the kit attested is noted all the same, also
/// when a recovery with the kit reads it and then loses the folder.
#[test]
fn adr_0091_an_attested_event_is_noted_whichever_key_this_pc_lacks() {
    let (_dir, transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.world.authority);
    team.round(authority);
    let granted_under = team.peer(authority).org.current().unwrap();
    let recovery = RecoveryKey::recover(&team.kit[0], &team.kit[1], &team.recovery_fingerprint).unwrap();
    let another = ContentKey::first(wp, &SeededEntropy::new(708)).unwrap();
    let later = rotation::rotate(&another, 9, &granted_under, BTreeSet::new(), &SeededEntropy::new(709)).unwrap();
    let attested: BTreeSet<EventId> = [(1, another), (9, later.next_key)]
        .map(|(key_epoch, key)| {
            let author = team.peer(authority);
            let mut payload = author.store.events(wp).unwrap().pop().unwrap().payload;
            payload.body =
                EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
            let mut event =
                Sha256Names.name(Draft { workpack_id: wp, key_epoch, device_id: author.device_id(), payload });
            event.attestation = Some(recovery.attest(event.meta.event_id));
            let sealed = envelope::seal(&event, &key, &author.identity, team.entropy.as_ref()).unwrap();
            transport.put(wp, &ObjectName::event(event.meta.event_id), &sealed).unwrap();
            event.meta.event_id
        })
        .into();

    let noted = |pc: &common::Peer| pc.store.attested_events(false, 9).unwrap().into_iter().collect::<BTreeSet<_>>();
    let bid_manager = team.peer(team.world.bid_manager);
    bid_manager.pull(wp);
    assert_eq!(noted(bid_manager), attested);
    let mut new_pc = successor_of_the_lost_authority(&mut team);
    let folder = Arc::new(Flaky::new(FolderTransport::clone(&transport)));
    folder.allow_lists(2);
    new_pc.sync.transport = folder.clone();
    let recover = || new_pc.sync.recover_keys(wp, &recovery, &granted_under);
    assert_eq!(recover().map_err(|error| error.kind), Err(PortErrorKind::Unavailable));
    assert_eq!(noted(&new_pc), attested, "the recovery reads the folder once more after its pull");
    folder.allow_lists(usize::MAX);
    assert_eq!(recover().unwrap().epochs, vec![1]);
}

/// A folder that does one thing before the next sealed key goes into it.
struct BeforeAKey {
    folder: Arc<FolderTransport>,
    then: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Transport for BeforeAKey {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        if is_sealed_key(name) {
            let then = self.then.lock().unwrap().take();
            if let Some(does) = then {
                does();
            }
        }
        self.folder.put(workpack_id, name, bytes)
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.folder.list(workpack_id)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.folder.get(workpack_id, name)
    }

    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.folder.destroy(workpack_id, name, seen)
    }
}

fn is_sealed_key(name: &ObjectName) -> bool {
    matches!(name.kind(), Some(ObjectKind::KeyGrant { .. } | ObjectKind::RecoveryGrant { .. }))
}

/// A pull has loaded the key to grant it again when the tender is deleted, and its grant is still on the way when the
/// sealed keys are taken out.
#[test]
fn fr_88_no_sealed_key_arrives_after_a_deletion_took_the_others_out() {
    let (dir, folder, mut team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.world.authority);
    team.round(authority);
    fs::remove_file(stored_file(&dir, &team, &ObjectName::recovery_grant(1))).unwrap();
    let on_the_way = Arc::new(BeforeAKey { folder: folder.clone(), then: Mutex::new(None) });
    let peer = team.peers.get_mut(&authority).unwrap();
    peer.sync.transport = on_the_way.clone();
    let deleting = peer.sync.clone();
    let (tell, deleted) = mpsc::channel();
    let (hand_out, later) = mpsc::channel();
    *on_the_way.then.lock().unwrap() = Some(Box::new(move || {
        std::thread::spawn(move || {
            deleting.vault.shred(wp, 1).unwrap();
            tell.send(deleting.destroy_grants(wp, true)).unwrap();
        });
        let at_once = deleted.recv_timeout(Duration::from_secs(1)).ok();
        hand_out.send((at_once, deleted)).unwrap();
    }));
    let _ = peer.sync.pull(wp);
    let (at_once, deleted) = later.recv().unwrap();
    assert_eq!(at_once.unwrap_or_else(|| deleted.recv().unwrap()), Ok(true));
    let left: Vec<ObjectName> = folder.list(wp).unwrap().into_iter().filter(is_sealed_key).collect();
    assert_eq!(left, []);
}

/// The store refuses an event that this PC opened, with whatever it is to keep first.
#[test]
fn adr_0091_an_attested_event_that_the_store_refused_is_noted_later() {
    let (_dir, transport, team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.world.authority);
    team.round(authority);
    let author = team.peer(authority);
    let recovery = RecoveryKey::recover(&team.kit[0], &team.kit[1], &team.recovery_fingerprint).unwrap();
    let own = author.store.events(wp).unwrap().into_iter().rfind(|event| event.meta.device_id == author.device_id());
    let mut payload = own.unwrap().payload;
    payload.body = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::ClientRequested });
    let mut event = Sha256Names.name(Draft { workpack_id: wp, key_epoch: 1, device_id: author.device_id(), payload });
    event.attestation = Some(recovery.attest(event.meta.event_id));
    let key = author.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let sealed = envelope::seal(&event, &key, &author.identity, team.entropy.as_ref()).unwrap();
    transport.put(wp, &ObjectName::event(event.meta.event_id), &sealed).unwrap();

    let reader = team.peer(team.world.bid_manager);
    reader.events.fail_commits.store(1, Ordering::SeqCst);
    let failed = reader.sync.pull(wp).unwrap().failed;
    assert!(failed.iter().any(|(event_id, _)| *event_id == event.meta.event_id), "{failed:?}");
    let noted = |opened| reader.store.attested_events(opened, 9).unwrap();
    assert_eq!((noted(true), noted(false)), (vec![], vec![]));
    reader.sync.note_the_refused().unwrap();
    assert_eq!((noted(true), noted(false)), (vec![event.meta.event_id], vec![]), "this PC opened it");
}

/// The directory goes before a deletion, because it can name a new kit. A folder that refuses it does not stop the
/// deletion.
#[test]
fn adr_0091_a_deletion_goes_out_although_the_directory_cannot_be_put_first() {
    let (dir, transport, mut team) = team_with_the_scripted_tender();
    let (wp, authority) = (team.workpack_id(), team.world.authority);
    let recovery = RecoveryKey::recover_listed(
        &team.kit[0],
        &team.kit[2],
        &team.peer(authority).org.current().unwrap().recovery_public(),
    )
    .unwrap();
    let withdrawn = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 3650 };
    team.write(authority, EventBody::OutcomeRecorded(withdrawn));
    let directory = ObjectName::directory(team.peer(authority).org.current().unwrap().serial());
    let _ = fs::remove_file(stored_file(&dir, &team, &directory));
    let refusing = Arc::new(Flaky::new(FolderTransport::clone(&transport)));
    *refusing.refused.lock().unwrap() = Some(directory);
    let peer = team.peers.get_mut(&authority).unwrap();
    peer.sync.transport = refusing;
    let deletion = peer.sync.request_early_shred(wp, &peer.actor(), &recovery).unwrap();
    assert_eq!(peer.sync.push().stopped, None);
    assert!(transport.list(wp).unwrap().contains(&ObjectName::event(deletion)));
}
