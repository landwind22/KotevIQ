#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic is a failed assertion")]
//! The independent review of ADR-0042 to ADR-0045 across PCs on one shared folder (ADR-0048).
//! Each test asserts what the owner's rule needs (ADR-0031); the review's were red on 9cdb688.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use common::{Counted, Peer, Team, scripted, shared_folder, team_on};
use kotev_app::ports::{ObjectKind, ObjectName, Transport, WorkPackStore as _};
use kotev_app::{ProposedKeep, TakeOverProposal};
use kotev_crypto::directory::{self, DeviceStatus, DirectoryEntry, VerifiedDirectory};
use kotev_crypto::enrolment::{PinStore as _, RePin};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::grant::{self, GrantTo};
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::vault::KeyVault as _;
use kotev_crypto::{ContentKey, ContentKeyId, envelope, rotation};
use kotev_domain::DomainError;
use kotev_domain::event::{
    CriticalFlagSet, DocumentAdded, EventBody, KeyEpochRotated, OutcomeRecorded, ShredReason, TakeOver,
    TenderShredRequested,
};
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use kotev_domain::org::{Package, Role};
use kotev_domain::tender::{DocKind, Outcome, ReadabilityReport, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_sync::FolderTransport;
use kotev_testkit::fixtures::{id, sha, text};
use tempfile::TempDir;

fn later(team: &Team, minutes: i64) -> UtcMillis {
    UtcMillis::new(team.world.now.get() + minutes * 60_000).unwrap()
}

fn doc(n: u8) -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(7_200_000 + u64::from(n)),
        file_name: text("Annex.pdf"),
        sha256: sha(90 + n),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

struct Scene {
    dir: TempDir,
    transport: Arc<FolderTransport>,
    team: Team,
    thief: Peer,
    flagged: EventId,
    lost_at: UtcMillis,
}

/// As `review_41`'s scene: the Authority flags the tender at minute 10, its PC is stolen at minute
/// 20, and from minute 30 the thief holds the sequencer and the pinned Authority key.
fn stolen() -> Scene {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let authority = team.world.authority;
    team.set_clocks(later(&team, 10));
    let flagged = team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    team.round(authority);
    let lost_at = later(&team, 20);
    team.set_clocks(later(&team, 30));
    let thief = team.peers.remove(&authority).unwrap();
    Scene { dir, transport, team, thief, flagged, lost_at }
}

/// The UC-13 ceremony as `review_41`'s helper runs it, with the software's own proposals taken as
/// they come: a new PC for the Authority key, its directory, a re-pin on every team PC, two
/// shares, the keys back, a take-over from the sequencer of the successor's view with the `keep`
/// and the removals the bid manager's PC, which synced before the loss, proposes (ADR-0048), then
/// the successor's rotation. Returns the proposals.
fn ceremony(s: &mut Scene) -> (Option<EventId>, BTreeSet<DeviceId>) {
    ceremony_then(s, |_| {})
}

/// [`ceremony`], with `thief` run on the shared folder after the take-over, before the rotation.
fn ceremony_then(s: &mut Scene, thief: impl FnOnce(&Scene)) -> (Option<EventId>, BTreeSet<DeviceId>) {
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    let old_key = s.team.peer(bm).store.pinned().unwrap().unwrap().authority;
    let old_directory: VerifiedDirectory = directory::verify(&s.team.signed, &old_key, 0).unwrap();
    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    s.team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    s.team.signed = directory::sign(&s.team.listed, &successor.identity, Package::Core).unwrap();
    s.team.enrol(&successor);
    let code = s.team.authority_code();
    for key in [bm, hse, fin] {
        s.team.peer(key).org.enrol(&s.team.signed, &code, RePin::Confirmed).unwrap();
    }
    let recovery =
        RecoveryKey::recover_listed(&s.team.kit[0], &s.team.kit[2], &old_directory.recovery_public()).unwrap();
    successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    successor.clock.set(later(&s.team, 40));
    successor.pull(wp);
    let proposal = s.team.peer(bm).sync.take_over_proposal(wp, s.thief.device_id(), s.lost_at, successor.device_id());
    let TakeOverProposal { keep, removed, review } = proposal.unwrap();
    let (keep, proposed) = (keep.known().unwrap(), removed.into_iter().chain(review).collect::<BTreeSet<_>>());
    let from = successor.fold(wp).sequencer.unwrap();
    let body = TakeOver { from, keep, removed: proposed.clone() };
    successor.sync.take_over_removing(wp, &successor.actor(), body, &recovery).unwrap();
    drop(recovery);
    s.team.peers.insert(authority, successor);
    s.team.set_clocks(later(&s.team, 40));
    s.team.round(authority);
    thief(s);
    let successor = s.team.peer(authority);
    successor.sync.rotate_key(wp, &successor.actor(), BTreeSet::from([s.thief.device_id()])).unwrap();
    s.team.round(authority);
    (keep, proposed)
}

/// K3. In the window the thief, still the active Authority PC in every member's directory, grants
/// each member a key of its own for epoch 2, with no rotation event, then deletes its grant files.
/// The successor's rotation names epoch 2 with a fresh key. No member took the thief's key, since
/// no counted rotation committed to it, so every member takes the successor's.
#[test]
fn r44_k3_no_member_keeps_a_key_the_thief_granted_for_a_future_epoch_with_no_rotation() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    let current = s.thief.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let thief_directory = s.thief.org.current().unwrap();
    let thief_key =
        rotation::rotate(&current, 2, &thief_directory, BTreeSet::new(), &SeededEntropy::new(77)).unwrap().next_key;
    s.thief.store.store(&thief_key).unwrap();
    let mut slots = Vec::new();
    for device in thief_directory.active_devices().iter().filter(|d| d.device_id != s.thief.device_id()) {
        let grant = grant::issue(&thief_key, GrantTo::Device(device), &s.thief.identity, None, s.team.entropy.as_ref())
            .unwrap();
        s.transport.put(wp, &grant.name, &grant.bytes).unwrap();
        slots.push(grant.name);
    }
    for key in [bm, hse, fin] {
        s.team.peer(key).pull(wp);
        assert!(!s.team.peer(key).holds_key(wp, 2), "{key} took the thief's key for epoch 2 with no rotation held");
    }
    for name in &slots {
        std::fs::remove_file(s.dir.path().join(wp.to_string()).join(name.as_str())).unwrap();
    }

    ceremony(&mut s);
    for key in [authority, bm, hse, fin] {
        let fold = s.team.fold(key);
        println!("{key}: key epoch after the successor's rotation {}", fold.state.tender.unwrap().key_epoch);
    }
    s.team.set_clocks(later(&s.team, 70));
    let after = s.team.write(bm, doc(1));
    s.team.round(bm);
    s.thief.pull(wp);
    let thief_read = s.thief.store.events(wp).unwrap().iter().any(|e| e.meta.event_id == after);
    let successor_read = s.team.peer(authority).store.events(wp).unwrap().iter().any(|e| e.meta.event_id == after);
    println!("the stolen PC opened the bid manager's later document: {thief_read}");
    println!("the successor's PC opened the bid manager's later document: {successor_read}");
    assert!(successor_read, "the successor's PC cannot open what the bid manager wrote after the rotation");
    assert!(!thief_read, "the stolen PC opened the bid manager's document written after the successor's rotation");
}

/// P2. The finance lead's PC is honest and was listed long before the loss, but its first event in
/// this tender is written after the loss. The proposal does not name it, since a team PC saw it
/// listed before the loss, so its document and its place in the tender stay.
#[test]
fn r44_p2_an_honest_pc_whose_first_event_came_after_the_loss_is_not_proposed_for_removal() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    let fin_device = s.team.peer(fin).device_id();
    let before = s.team.peer(bm).store.events(wp).unwrap().iter().filter(|e| e.meta.device_id == fin_device).count();
    assert_eq!(before, 0, "control: the finance lead wrote nothing in this tender before the loss");
    let added = s.team.write(fin, doc(3));
    s.team.round(fin);

    let (_, proposed) = ceremony(&mut s);
    println!("proposed for removal: {proposed:?}; the finance lead's PC is {fin_device}");
    let mut lost_on = Vec::new();
    for key in [authority, bm, hse, fin] {
        let fold = s.team.fold(key);
        if !fold.applied().any(|e| e == added) || fold.state.removed_devices.contains(&fin_device) {
            lost_on.push(key);
        }
    }
    s.team.set_clocks(later(&s.team, 80));
    let next = s.team.peer(fin).service.execute(wp, &s.team.peer(fin).actor(), doc(4));
    println!("the finance lead's next write: {next:?}");
    assert!(!proposed.contains(&fin_device), "the software proposed the honest finance lead's PC: {proposed:?}");
    assert!(lost_on.is_empty(), "PCs on which the finance lead's document is gone and its PC removed: {lost_on:?}");
    assert_ne!(next.err(), Some(kotev_app::AppError::Domain(DomainError::NotAllowed)));
}

/// B1. After the loss the thief sets the stolen PC's clock back to before the loss and withdraws
/// the tender. A team PC first held the withdrawal after the loss, so its proposal keeps the
/// event before it, and the withdrawal stands on no PC.
#[test]
fn r44_b1_a_withdrawal_the_thief_back_dated_is_not_the_keep_the_software_proposes() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    s.thief.clock.set(later(&s.team, 15));
    let closed = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    let withdrawn = s.thief.service.execute(wp, &s.thief.actor(), EventBody::OutcomeRecorded(closed)).unwrap();
    assert_eq!(s.thief.sync.push().stopped, None);
    for key in [bm, hse, fin] {
        s.team.peer(key).pull(wp);
    }
    let (keep, _) = ceremony(&mut s);
    println!(
        "the stolen PC's last event before the loss: {}; proposed keep: {keep:?}; the thief's: {withdrawn}",
        s.flagged
    );
    let mut closed_on = Vec::new();
    for key in [authority, bm, hse, fin] {
        let fold = s.team.fold(key);
        if fold.state.tender.as_ref().is_some_and(|t| t.status == TenderStatus::Closed) {
            closed_on.push(key);
        }
    }
    println!("PCs on which the thief's withdrawal stands after the ceremony: {closed_on:?}");
    assert!(closed_on.is_empty(), "PCs on which the thief's withdrawal stands after the ceremony: {closed_on:?}");
    assert_eq!(keep, Some(s.flagged), "the software proposed the thief's back-dated withdrawal as the event to keep");
}

/// D1 (ADR-0042, the directory put-back), admitted until the last PC re-pins (ADR-0048). The
/// successor signs directory serial 2 under its new key. The bid manager re-pins; the HSE lead has
/// not yet. The thief signs serial 2 under the old key and swaps the file once. The re-pinned PC
/// sets the old key's directory aside, which the thief holds; the HSE lead cannot tell the new key
/// from a stranger's and sets the new directory aside. The two exchange on every sync until the
/// HSE lead re-pins, but the set-aside files do not pile up, and once it re-pins the new key's
/// directory stays.
#[test]
fn r44_d1_two_honest_pcs_pinned_to_two_authority_keys_stop_undoing_each_other_once_both_re_pin() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse) = (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead);
    let old_serial = s.team.listed.serial;
    let mut thief_listed = s.team.listed.clone();
    thief_listed.serial = old_serial + 1;
    let under_old_key = directory::sign(&thief_listed, &s.thief.identity, Package::Core).unwrap();

    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    s.team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial = old_serial + 1;
    let under_new_key = directory::sign(&s.team.listed, &successor.identity, Package::Core).unwrap();
    s.team.signed.clone_from(&under_new_key);
    s.team.enrol(&successor);
    let code = s.team.authority_code();
    s.team.peer(bm).org.enrol(&under_new_key, &code, RePin::Confirmed).unwrap();
    let name = ObjectName::directory(old_serial + 1);
    s.transport.put(wp, &name, &under_new_key).unwrap();

    let path = s.dir.path().join(wp.to_string()).join(name.as_str());
    std::fs::remove_file(&path).unwrap();
    s.transport.put(wp, &name, &under_old_key).unwrap();
    s.team.peer(hse).pull(wp);
    assert_eq!(s.team.peer(hse).org.current().unwrap().serial(), old_serial + 1, "the HSE lead adopted the old key's");

    let set_aside = || {
        std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".set-aside"))
            .count()
    };
    for round in 0..5 {
        for key in [bm, hse] {
            let report = s.team.peer(key).pull(wp);
            println!("round {round} {key}: put back {:?}, files set aside so far {}", report.put_back, set_aside());
        }
    }
    assert!(set_aside() <= 2, "the set-aside files pile up: {}", set_aside());
    s.team.peer(hse).org.enrol(&under_new_key, &code, RePin::Confirmed).unwrap();
    let mut undone = 0;
    for _ in 0..3 {
        for key in [bm, hse] {
            undone += usize::from(s.team.peer(key).pull(wp).put_back.contains(&name));
        }
    }
    assert!(undone <= 1, "the two PCs still undo each other after both re-pinned: {undone}");
    assert_eq!(std::fs::read(&path).unwrap(), under_new_key, "the directory under the new key stays in the folder");
}

/// ADR-0048: a directory under a key no PC pinned is damage, however it verifies under the key it
/// carries, and what the shared folder says was set aside before changes nothing a PC decides.
/// Someone who can write the folder signs the organisation's next serial with a key of their own,
/// plants a set-aside file of those bytes, and swaps them in: the PC sets them aside and puts its
/// directory back. Deleting every set-aside file and swapping again changes nothing either.
#[test]
fn a_directory_under_a_key_no_pc_pinned_is_repaired_whatever_the_folder_says_was_set_aside() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let bm = team.world.bid_manager;
    let held = team.signed.clone();
    let name = ObjectName::directory(team.listed.serial);
    let stranger = kotev_crypto::DeviceIdentity::generate(id(9_005), &SeededEntropy::new(9)).unwrap();
    let mut listed = team.listed.clone();
    for entry in listed.devices.iter_mut().filter(|e| e.role == Role::Authority) {
        entry.device = stranger.public().unwrap();
    }
    let junk = directory::sign(&listed, &stranger, Package::Core).unwrap();
    let folder = dir.path().join(wp.to_string()).join("directory");
    let hash = kotev_app::ports::Digest::sha256(&kotev_crypto::Sha256Digest, &junk);
    let slot = name.as_str().rsplit('/').next().unwrap();
    let planted = folder.join(format!(".set-aside.{slot}.{}", hash.as_str()));
    std::fs::write(&planted, &junk).unwrap();
    for _ in 0..2 {
        std::fs::remove_file(dir.path().join(wp.to_string()).join(name.as_str())).unwrap();
        transport.put(wp, &name, &junk).unwrap();
        let report = team.peer(bm).pull(wp);
        assert!(report.put_back.contains(&name), "the PC repairs the directory: {report:?}");
        assert_eq!(transport.get(wp, &name).unwrap(), held);
        for entry in std::fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name().to_string_lossy().starts_with(".set-aside") {
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
    }
}

/// B2. After the loss the thief sets the stolen PC's clock back to before the loss and rotates to
/// the last epoch an integer holds, with a client that does not grant the key. The proposal keeps
/// the event before it, so the take-over is sealed under a key the successor holds and the next
/// rotation is possible.
#[test]
fn r44_b2_a_back_dated_rotation_to_the_last_epoch_does_not_stop_the_ceremony_or_the_next_rotation() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    s.thief.clock.set(later(&s.team, 15));
    let burn = EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: u32::MAX, removed: BTreeSet::new() });
    let burned = s.thief.service.execute(wp, &s.thief.actor(), burn).unwrap();
    // The honest push would grant every epoch up to the new one first, so the thief uploads by hand.
    let event = s.thief.store.events(wp).unwrap().into_iter().find(|e| e.meta.event_id == burned).unwrap();
    let key = s.thief.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let sealed = envelope::seal(&event, &key, &s.thief.identity, s.team.entropy.as_ref()).unwrap();
    s.transport.put(wp, &ObjectName::event(burned), &sealed).unwrap();
    for key in [bm, hse, fin] {
        s.team.peer(key).pull(wp);
        assert_eq!(s.team.fold(key).state.tender.unwrap().key_epoch, u32::MAX, "{key}: the window");
    }

    let old_key = s.team.peer(bm).store.pinned().unwrap().unwrap().authority;
    let old_directory: VerifiedDirectory = directory::verify(&s.team.signed, &old_key, 0).unwrap();
    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    s.team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    s.team.signed = directory::sign(&s.team.listed, &successor.identity, Package::Core).unwrap();
    s.team.enrol(&successor);
    let code = s.team.authority_code();
    for key in [bm, hse, fin] {
        s.team.peer(key).org.enrol(&s.team.signed, &code, RePin::Confirmed).unwrap();
    }
    let recovery =
        RecoveryKey::recover_listed(&s.team.kit[0], &s.team.kit[2], &old_directory.recovery_public()).unwrap();
    successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    successor.clock.set(later(&s.team, 40));
    successor.pull(wp);
    let proposal = s.team.peer(bm).sync.take_over_proposal(wp, s.thief.device_id(), s.lost_at, successor.device_id());
    let TakeOverProposal { keep, removed, review } = proposal.unwrap();
    let (keep, removed) = (keep.known().unwrap(), removed.into_iter().chain(review).collect::<BTreeSet<_>>());
    println!(
        "the stolen PC's last event before the loss: {}; proposed keep: {keep:?}; the thief's: {burned}",
        s.flagged
    );
    let from = successor.fold(wp).sequencer.unwrap();
    let written =
        successor.sync.take_over_removing(wp, &successor.actor(), TakeOver { from, keep, removed }, &recovery);
    drop(recovery);
    let pushed = successor.sync.push();
    let rotated = successor.sync.rotate_key(wp, &successor.actor(), BTreeSet::from([s.thief.device_id()]));
    println!("the take-over: {written:?}; its upload stopped with: {:?}", pushed.stopped);
    println!("the successor's rotation: {rotated:?}");
    println!("the successor's key epoch: {}", successor.fold(wp).state.tender.unwrap().key_epoch);
    assert_eq!(keep, Some(s.flagged), "the software proposed the thief's back-dated rotation as the event to keep");
    assert_eq!(pushed.stopped, None, "the successor's PC cannot upload its take-over");
    assert!(rotated.is_ok(), "no rotation is possible: {rotated:?}");
}

/// D2. The Authority signs serial 2, which lists the finance lead's PC as inactive, and every PC
/// but the HSE lead's takes it. Someone who can write to the shared folder, with no key at all,
/// swaps the file named for serial 2 for the bytes of serial 1. They verify under the pinned key
/// but are not serial 2, so a PC that holds serial 2 puts it back, and the HSE lead's PC takes it.
#[test]
fn r44_d2_an_older_directory_swapped_in_under_a_newer_name_is_put_right_by_the_pcs_that_hold_the_newer_one() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm, hse, fin) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);
    let first = team.signed.clone();
    let fin_device = team.peer(fin).device_id();
    team.deactivate(fin_device);
    let second = team.sign_directory();
    let name = ObjectName::directory(team.listed.serial);
    transport.put(wp, &name, &second).unwrap();
    team.peer(bm).pull(wp);
    assert_eq!(team.peer(bm).org.current().unwrap().serial(), 2, "control: the bid manager took serial 2");

    let path = dir.path().join(wp.to_string()).join(name.as_str());
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, &first).unwrap();
    for round in 0..3 {
        for key in [authority, bm, hse] {
            let report = team.peer(key).pull(wp);
            println!(
                "round {round} {key}: serial held {}, put back {:?}, refused {:?}",
                team.peer(key).org.current().unwrap().serial(),
                report.put_back,
                report.refused
            );
        }
    }
    let stored = std::fs::read(&path).unwrap();
    println!("the file named for serial 2 holds serial 1's bytes: {}", stored == first);
    assert_eq!(team.peer(hse).org.current().unwrap().serial(), 2, "the HSE lead's PC never takes serial 2");
    assert!(!team.peer(hse).org.current().unwrap().is_active(fin_device));
}

/// B3. After the loss the thief sets the stolen PC's clock back to before the loss, withdraws the
/// tender with zero days of retention and asks for the retention shred. The proposal keeps the
/// event before them, so the take-over cuts the request, and ninety days later the PC that
/// created the tender has nothing to confirm and no PC purges it.
#[test]
fn r44_b3_a_back_dated_retention_request_of_the_thief_is_not_confirmed_by_the_creators_pc_after_the_ceremony() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    s.thief.clock.set(later(&s.team, 15));
    let closed = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    s.thief.service.execute(wp, &s.thief.actor(), EventBody::OutcomeRecorded(closed)).unwrap();
    s.thief.clock.set(later(&s.team, 16));
    let ask = EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::RetentionReached });
    let request = s.thief.service.execute(wp, &s.thief.actor(), ask).unwrap();
    assert_eq!(s.thief.sync.push().stopped, None);
    for key in [bm, hse, fin] {
        s.team.peer(key).pull(wp);
    }
    let (keep, _) = ceremony(&mut s);
    println!("proposed keep: {keep:?}; the thief's back-dated request: {request}");
    for key in [authority, bm, hse, fin] {
        assert!(s.team.peer(key).store.shredded(wp).unwrap().is_none(), "{key}: control, nothing is purged yet");
    }

    s.team.set_clocks(later(&s.team, 91 * 24 * 60));
    s.team.peer(bm).pull(wp);
    let confirmed = s.team.peer(bm).service.confirm_retention_shred(wp, &s.team.peer(bm).actor());
    println!("the creator's PC, 91 days later, on its own sync: {confirmed:?}");
    let _ = s.team.peer(bm).sync.push();
    let mut purged = Vec::new();
    for key in [authority, bm, hse, fin] {
        let _ = s.team.peer(key).sync.pull(wp);
        if s.team.peer(key).store.shredded(wp).unwrap().is_some() {
            purged.push(key);
        }
    }
    println!("PCs that purged the tender with no share used: {purged:?}");
    assert!(confirmed.is_err(), "the creator's honest software confirmed the thief's request");
    assert!(purged.is_empty(), "PCs that purged the tender with no share used: {purged:?}");
}

/// ADR-0048, the replacement half of K3. In the window the thief, still the sequencer, rotates
/// to epoch 2 with the honest software and every member takes its key. It then deletes that
/// rotation and every grant of epoch 2 from the shared folder, so the successor, which never saw
/// them, names epoch 2 again with a fresh key. On every member the take-over cut the thief's
/// rotation, so the rotation that counts for epoch 2 is the successor's, and each member
/// replaces the thief's key with the one the successor's rotation commits to.
///
/// Since ADR-0053 a team PC that holds a later key grants it to the Authority's PC, and a listed
/// grant of epoch 2 makes the successor name epoch 3. So the thief deletes the grants of epoch 2
/// once more, after the team PC that proposes the take-over has synced.
#[test]
fn a_held_key_the_counted_rotation_does_not_commit_to_is_replaced_by_the_one_it_does() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    let rotated = s.thief.sync.rotate_key(wp, &s.thief.actor(), BTreeSet::new()).unwrap();
    assert_eq!(s.thief.sync.push().stopped, None);
    for key in [bm, hse, fin] {
        s.team.peer(key).pull(wp);
        assert!(s.team.peer(key).holds_key(wp, 2), "{key}: control, the thief's rotation counts in the window");
    }
    let folder = s.dir.path().join(wp.to_string());
    let deletes = |s: &Scene| {
        for name in s.transport.list(wp).unwrap() {
            let epoch_2 = matches!(
                name.kind(),
                Some(ObjectKind::KeyGrant { epoch: 2, .. } | ObjectKind::RecoveryGrant { epoch: 2 })
            );
            if epoch_2 || name == ObjectName::event(rotated) {
                std::fs::remove_file(folder.join(name.as_str())).unwrap();
            }
        }
    };
    deletes(&s);

    ceremony_then(&mut s, deletes);
    assert_eq!(s.team.fold(authority).state.tender.unwrap().key_epoch, 2, "control: the successor named epoch 2 again");
    s.team.set_clocks(later(&s.team, 70));
    let after = s.team.write(bm, doc(1));
    s.team.round(bm);
    s.thief.pull(wp);
    let thief_read = s.thief.store.events(wp).unwrap().iter().any(|e| e.meta.event_id == after);
    let successor_read = s.team.peer(authority).store.events(wp).unwrap().iter().any(|e| e.meta.event_id == after);
    assert!(successor_read, "the successor's PC cannot open what the bid manager wrote after the rotation");
    assert!(!thief_read, "the stolen PC opened what the bid manager wrote after the successor's rotation");
}

/// ADR-0048, the case ADR-0046 left open. The PC that created the tender seals a key of its own
/// making, with its creation proof, to a PC the Authority lists later, before the Authority's PC
/// grants it. The creation commits to the real key, so the new PC refuses the grant and sets it
/// aside, the Authority's PC grants the slot again, and the new PC opens the tender.
#[test]
fn a_first_key_the_creation_does_not_commit_to_is_set_aside_and_granted_again() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let authority = team.world.authority;
    let newcomer = team.new_pc(id(9_002), id(305));
    team.listed.devices.push(DirectoryEntry {
        device: newcomer.identity.public().unwrap(),
        key_id: id(9_002),
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    team.sign_directory();
    team.enrol(&newcomer);
    let creation = team.peer(authority).store.events_of_type(wp, "TenderCreated").unwrap().remove(0);
    let creator = team.peers.values().find(|p| p.device_id() == creation.meta.device_id).unwrap();
    let proof = kotev_crypto::names::payload_hash(&creation.payload);
    let own_making = ContentKey::first(wp, &SeededEntropy::new(5)).unwrap();
    let to = newcomer.identity.public().unwrap();
    let forged =
        grant::issue(&own_making, GrantTo::Device(&to), &creator.identity, proof, team.entropy.as_ref()).unwrap();
    transport.put(wp, &forged.name, &forged.bytes).unwrap();

    let first = newcomer.pull(wp);
    assert!(
        first.refused.contains(&(forged.name.clone(), kotev_sync::round::KEY_NOT_COMMITTED)),
        "the new PC refuses the creator's key of its own making: {:?}",
        first.refused
    );
    assert!(!newcomer.holds_key(wp, 1), "the new PC kept a key the creation does not commit to");
    team.peer(authority).pull(wp);
    newcomer.pull(wp);
    assert!(newcomer.fold(wp).state.tender.is_some(), "the new PC opens the tender with the key the Authority granted");
}

/// ADR-0048: the successor's PC first saw every PC listed after the loss, so it cannot tell the
/// lost PC's events from what the thief back-dated, and proposes no take-over. A team PC that
/// synced before the loss proposes it.
#[test]
fn a_pc_that_did_not_sync_before_the_loss_proposes_no_take_over() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm) = (s.team.world.authority, s.team.world.bid_manager);
    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    s.team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    s.team.signed = directory::sign(&s.team.listed, &successor.identity, Package::Core).unwrap();
    successor.clock.set(later(&s.team, 40));
    s.team.enrol(&successor);
    successor.pull(wp);
    let refused = successor.sync.take_over_proposal(wp, s.thief.device_id(), s.lost_at, successor.device_id());
    assert_eq!(refused, Err(kotev_app::NOT_SYNCED_BEFORE_THE_LOSS.into()));
    let proposal = s.team.peer(bm).sync.take_over_proposal(wp, s.thief.device_id(), s.lost_at, successor.device_id());
    assert_eq!(
        proposal.unwrap().keep,
        ProposedKeep::Event(s.flagged),
        "a team PC that synced before the loss proposes"
    );
}

/// ADR-0048, B2's last line. The person overrides the proposal and keeps the thief's back-dated
/// rotation to the last epoch an integer holds. The take-over would be sealed under that epoch,
/// whose key no honest PC holds, and no rotation could follow it, so the successor's PC refuses
/// to write it and its outbox stays empty.
#[test]
fn a_take_over_that_keeps_a_state_this_pc_cannot_seal_or_rotate_on_is_refused() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    s.thief.clock.set(later(&s.team, 15));
    let burn = EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: u32::MAX, removed: BTreeSet::new() });
    let burned = s.thief.service.execute(wp, &s.thief.actor(), burn).unwrap();
    let event = s.thief.store.events(wp).unwrap().into_iter().find(|e| e.meta.event_id == burned).unwrap();
    let key = s.thief.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let sealed = envelope::seal(&event, &key, &s.thief.identity, s.team.entropy.as_ref()).unwrap();
    s.transport.put(wp, &ObjectName::event(burned), &sealed).unwrap();
    for key in [bm, hse, fin] {
        s.team.peer(key).pull(wp);
    }
    let old_key = s.team.peer(bm).store.pinned().unwrap().unwrap().authority;
    let old_directory: VerifiedDirectory = directory::verify(&s.team.signed, &old_key, 0).unwrap();
    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    s.team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    s.team.signed = directory::sign(&s.team.listed, &successor.identity, Package::Core).unwrap();
    s.team.enrol(&successor);
    let recovery =
        RecoveryKey::recover_listed(&s.team.kit[0], &s.team.kit[2], &old_directory.recovery_public()).unwrap();
    successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    successor.pull(wp);
    let from = successor.fold(wp).sequencer.unwrap();
    let body = TakeOver { from, keep: Some(burned), removed: BTreeSet::from([s.thief.device_id()]) };
    let refused = successor.sync.take_over_removing(wp, &successor.actor(), body, &recovery);
    assert_eq!(refused, Err(kotev_sync::round::TAKE_OVER_UNSEALABLE.into()));
    assert!(successor.queued().is_empty(), "nothing is written");
}

/// ADR-0048: the creation commits to the first key, and its name, the Work Pack's ID, is made of
/// that commitment, so every copy of it commits to the one first key. The creating PC's key holder
/// seals a copy of the creation under a key of its own making, swaps it into the shared folder, and
/// grants that key to a PC the Authority lists later. The copy opens with that key but commits to
/// the real one, so the PC refuses the key. A grant of the real key that does not open the swapped
/// copy waits and is never set aside, and the Authority's PC puts back the creation it holds.
#[test]
fn a_copy_of_the_creation_sealed_under_another_key_still_commits_to_the_real_first_key() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let authority = team.world.authority;
    let newcomer = team.new_pc(id(9_002), id(305));
    team.listed.devices.push(DirectoryEntry {
        device: newcomer.identity.public().unwrap(),
        key_id: id(9_002),
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    team.sign_directory();
    team.enrol(&newcomer);
    let creation = team.peer(authority).store.events_of_type(wp, "TenderCreated").unwrap().remove(0);
    let creator = team.peers.values().find(|p| p.device_id() == creation.meta.device_id).unwrap();
    let own_making = ContentKey::first(wp, &SeededEntropy::new(6)).unwrap();
    let copy = envelope::seal(&creation, &own_making, &creator.identity, team.entropy.as_ref()).unwrap();
    let name = ObjectName::event(creation.meta.event_id);
    let path = dir.path().join(wp.to_string()).join(name.as_str());
    let swap = || {
        std::fs::remove_file(&path).unwrap();
        transport.put(wp, &name, &copy).unwrap();
    };
    swap();
    let proof = kotev_crypto::names::payload_hash(&creation.payload);
    let to = newcomer.identity.public().unwrap();
    let forged =
        grant::issue(&own_making, GrantTo::Device(&to), &creator.identity, proof, team.entropy.as_ref()).unwrap();
    transport.put(wp, &forged.name, &forged.bytes).unwrap();

    let first = newcomer.pull(wp);
    assert!(
        first.refused.contains(&(forged.name.clone(), kotev_sync::round::KEY_NOT_COMMITTED)),
        "the copy opens with the creator's key and commits to another: {:?}",
        first.refused
    );
    assert!(!newcomer.holds_key(wp, 1));
    team.peer(authority).pull(wp);
    swap();
    let waiting = newcomer.pull(wp);
    assert!(
        waiting.waiting.contains(&(forged.name.clone(), kotev_sync::round::CREATION_DOES_NOT_OPEN)),
        "the Authority's grant of the real key waits while the swapped copy stands: {waiting:?}"
    );
    assert!(transport.list(wp).unwrap().contains(&forged.name), "and it is not set aside");
    let put_back = team.peer(authority).pull(wp).put_back;
    assert!(put_back.contains(&name), "the Authority's PC puts back the creation it holds: {put_back:?}");
    newcomer.pull(wp);
    assert!(newcomer.holds_key(wp, 1));
    assert!(newcomer.fold(wp).state.tender.is_some(), "the new PC opens the tender with the real first key");
}

/// ADR-0051: a PC the Authority lists after the tender opened.
fn listed_later(team: &mut Team) -> Peer {
    let newcomer = team.new_pc(id(9_002), id(305));
    team.listed.devices.push(DirectoryEntry {
        device: newcomer.identity.public().unwrap(),
        key_id: id(9_002),
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    team.sign_directory();
    team.enrol(&newcomer);
    team.peer(team.world.authority).pull(team.workpack_id());
    newcomer
}

/// Deletes from the folder every first-key grant but `kept`'s, so no listed grant names the creation.
fn delete_grants_naming_the_creation(pack: &Path, transport: &FolderTransport, wp: WorkpackId, kept: &ObjectName) {
    for name in transport.list(wp).unwrap() {
        let first_key =
            matches!(name.kind(), Some(ObjectKind::KeyGrant { epoch: 1, .. } | ObjectKind::RecoveryGrant { epoch: 1 }));
        if first_key && name != *kept {
            std::fs::remove_file(pack.join(name.as_str())).unwrap();
        }
    }
}

/// ADR-0051.
#[test]
fn an_unreadable_or_junk_event_file_beside_the_creation_does_not_delay_a_first_key() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let newcomer = listed_later(&mut team);
    let pack = dir.path().join(wp.to_string());
    delete_grants_naming_the_creation(&pack, &transport, wp, &ObjectName::key_grant(1, newcomer.device_id()));
    let event_sorting_first = |last: u8| {
        let mut bytes = [0; 32];
        bytes[31] = last;
        pack.join(ObjectName::event(EventId::from_bytes(bytes)).as_str())
    };
    std::fs::write(event_sorting_first(0), vec![b'{'; envelope::MAX_ENVELOPE_BYTES + 1]).unwrap();
    std::fs::write(event_sorting_first(1), b"junk").unwrap();

    let report = newcomer.pull(wp);
    assert!(
        newcomer.holds_key(wp, 1),
        "the first key waits behind files that are not the creation: {:?}",
        report.refused
    );
    assert!(newcomer.fold(wp).state.tender.is_some(), "the new PC opens the tender");
}

/// ADR-0051.
#[test]
fn the_pull_that_takes_a_first_key_from_the_authority_reads_the_creation_and_no_other_event_twice() {
    let (_dir, folder) = shared_folder();
    let counted = Arc::new(Counted::new(folder.as_ref().clone()));
    let shared: Arc<dyn Transport> = counted.clone();
    let world = scripted();
    let mut team = Team::new(world.clone(), move |_| shared.clone());
    team.replay(&world.events);
    let wp = team.workpack_id();
    let newcomer = listed_later(&mut team);
    let creation = team.peer(team.world.authority).store.events_of_type(wp, "TenderCreated").unwrap().remove(0);
    let creation = ObjectName::event(creation.meta.event_id);
    let events: Vec<ObjectName> = counted
        .list(wp)
        .unwrap()
        .into_iter()
        .filter(|name| matches!(name.kind(), Some(ObjectKind::Event(_))))
        .collect();
    assert_ne!(events.first(), Some(&creation), "a search reads another event first");
    let no_device_of_the_directory = ObjectName::key_grant(1, id(0));
    counted.put(wp, &no_device_of_the_directory, b"junk").unwrap();

    let before = counted.reads();
    newcomer.pull(wp);
    assert!(newcomer.holds_key(wp, 1));
    let after = counted.reads();
    let reads: BTreeMap<&ObjectName, usize> =
        events.iter().map(|name| (name, after.get(name).unwrap_or(&0) - before.get(name).unwrap_or(&0))).collect();
    let once_and_the_creation_twice: BTreeMap<&ObjectName, usize> =
        events.iter().map(|name| (name, if *name == creation { 2 } else { 1 })).collect();
    assert_eq!(reads, once_and_the_creation_twice);
    assert_eq!(after.get(&no_device_of_the_directory), None, "a planted grant name is not read");
}

/// ADR-0051.
#[test]
fn a_creation_no_pc_can_read_refuses_the_first_key_and_leaves_the_grant_in_place() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let newcomer = listed_later(&mut team);
    let creation = team.peer(team.world.authority).store.events_of_type(wp, "TenderCreated").unwrap().remove(0);
    let path = dir.path().join(wp.to_string()).join(ObjectName::event(creation.meta.event_id).as_str());
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, vec![b'{'; envelope::MAX_ENVELOPE_BYTES + 1]).unwrap();

    let own_slot = ObjectName::key_grant(1, newcomer.device_id());
    let report = newcomer.pull(wp);
    assert!(
        report.refused.contains(&(own_slot.clone(), kotev_sync::folder::OBJECT_TOO_LARGE)),
        "the creation's read error is reported for the grant: {:?}",
        report.refused
    );
    assert!(transport.list(wp).unwrap().contains(&own_slot), "and the grant is not set aside");
    assert!(!newcomer.holds_key(wp, 1));
}

/// ADR-0048: when a PC was listed is when this PC first saw it in a directory it took, not when it
/// first pulled a Work Pack. A PC enrolled before the loss pulls this Work Pack for the first time
/// after it. Every honest PC was listed before the loss, so none is proposed; and this PC held
/// nothing of the Work Pack before the loss, so it proposes no `keep`.
#[test]
fn a_pc_listed_before_the_loss_is_not_proposed_by_a_pc_that_first_pulls_the_work_pack_after_it() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let authority = team.world.authority;
    let late = team.new_pc(id(9_003), id(306));
    team.listed.devices.push(DirectoryEntry {
        device: late.identity.public().unwrap(),
        key_id: id(9_003),
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    team.sign_directory();
    late.clock.set(later(&team, 5));
    team.enrol(&late);
    let lost_at = later(&team, 20);
    late.clock.set(later(&team, 30));
    let lost = team.peer(authority).device_id();
    let proposal = late.sync.take_over_proposal(wp, lost, lost_at, id(301)).unwrap();
    assert_eq!(proposal.review, BTreeSet::new(), "no PC listed before the loss is proposed");
    assert_eq!(proposal.keep, ProposedKeep::Unknown, "it held nothing of the Work Pack before the loss");
}

/// ADR-0048: a key a PC re-pinned away from never makes a directory right. After every team PC
/// re-pinned, the thief signs the successor's serial under the old key, with a puppet added, and
/// swaps it in. No re-pinned PC adopts it or leaves it: the first to sync sets it aside and puts
/// the successor's directory back, and the folder then keeps it with no further exchange.
#[test]
fn a_directory_the_old_authority_key_signed_after_the_re_pin_is_never_kept_or_adopted() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    let mut thiefs = s.team.listed.clone();
    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    s.team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    let honest = directory::sign(&s.team.listed, &successor.identity, Package::Core).unwrap();
    s.team.signed.clone_from(&honest);
    s.team.enrol(&successor);
    let code = s.team.authority_code();
    for key in [bm, hse, fin] {
        s.team.peer(key).org.enrol(&honest, &code, RePin::Confirmed).unwrap();
    }
    thiefs.serial = s.team.listed.serial;
    let puppet = s.team.new_pc(id(9_004), id(307));
    thiefs.devices.push(DirectoryEntry {
        device: puppet.identity.public().unwrap(),
        key_id: id(9_004),
        role: Role::DepartmentLead,
        status: DeviceStatus::Active,
    });
    let under_old_key = directory::sign(&thiefs, &s.thief.identity, Package::Core).unwrap();
    let name = ObjectName::directory(s.team.listed.serial);
    s.transport.put(wp, &name, &under_old_key).unwrap();

    let mut put_back = Vec::new();
    for _ in 0..3 {
        for key in [bm, hse, fin] {
            put_back.extend(s.team.peer(key).pull(wp).put_back.into_iter().filter(|n| *n == name));
            assert!(!s.team.peer(key).org.current().unwrap().is_active(puppet.device_id()), "{key} adopted it");
        }
    }
    assert_eq!(put_back.len(), 1, "one PC puts the successor's directory back, once");
    assert_eq!(s.transport.get(wp, &name).unwrap(), honest, "the successor's directory is in the folder");
}

/// ADR-0048: a key the counted rotation does not commit to is refused even from a device that may
/// grant its epoch. Before the Authority's rotation reaches the folder, a grant of a key of its own
/// making, signed by the Authority's device, fills the bid manager's slot of the new epoch, as a
/// thief still holding the old Authority key can before the team re-pins. The bid manager refuses
/// it and sets it aside, the Authority's PC grants the slot again, and the bid manager reads what
/// is written under the new key.
#[test]
fn a_grant_of_a_key_the_counted_rotation_does_not_commit_to_is_refused_and_granted_again() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm) = (team.world.authority, team.world.bid_manager);
    let pc = team.peer(authority);
    pc.sync.rotate_key(wp, &pc.actor(), BTreeSet::new()).unwrap();
    let epoch = pc.fold(wp).state.tender.unwrap().key_epoch;
    let current = pc.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let directory = pc.org.current().unwrap();
    let own_making =
        rotation::rotate(&current, epoch, &directory, BTreeSet::new(), &SeededEntropy::new(8)).unwrap().next_key;
    let to = team.peer(bm).identity.public().unwrap();
    let forged = grant::issue(&own_making, GrantTo::Device(&to), &pc.identity, None, team.entropy.as_ref()).unwrap();
    transport.put(wp, &forged.name, &forged.bytes).unwrap();
    assert_eq!(pc.sync.push().stopped, None);

    let first = team.peer(bm).pull(wp);
    assert!(
        first.refused.contains(&(forged.name.clone(), kotev_sync::round::KEY_NOT_COMMITTED)),
        "the bid manager refuses the key the rotation does not commit to: {:?}",
        first.refused
    );
    assert!(!team.peer(bm).holds_key(wp, epoch));
    pc.pull(wp);
    team.peer(bm).pull(wp);
    assert!(team.peer(bm).holds_key(wp, epoch), "the Authority's PC grants the slot again");
    let after = team.write(authority, doc(5));
    let read = team.round(authority);
    assert!(read[&bm].stored.contains(&after), "the bid manager reads what is written under the new key");
}

/// ADR-0048: the successor's recovery keeps a key of a later epoch only when the rotation the fold
/// counts commits to it. In the window the thief rotates to epoch 2 with the honest software, then
/// swaps the recovery grant of epoch 2 for one of a key of its own making, which it may still sign.
/// The successor takes back epoch 1, pulls the rotation, and refuses the swapped key.
#[test]
fn a_recovery_grant_of_a_key_the_counted_rotation_does_not_commit_to_is_not_kept() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (authority, bm) = (s.team.world.authority, s.team.world.bid_manager);
    s.thief.sync.rotate_key(wp, &s.thief.actor(), BTreeSet::new()).unwrap();
    assert_eq!(s.thief.sync.push().stopped, None);
    let current = s.thief.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let directory = s.thief.org.current().unwrap();
    let own_making =
        rotation::rotate(&current, 2, &directory, BTreeSet::new(), &SeededEntropy::new(10)).unwrap().next_key;
    let slot = directory.recovery_public();
    let forged =
        grant::issue(&own_making, GrantTo::Recovery(&slot), &s.thief.identity, None, s.team.entropy.as_ref()).unwrap();
    std::fs::remove_file(s.dir.path().join(wp.to_string()).join(forged.name.as_str())).unwrap();
    s.transport.put(wp, &forged.name, &forged.bytes).unwrap();

    let old_key = s.team.peer(bm).store.pinned().unwrap().unwrap().authority;
    let old_directory: VerifiedDirectory = directory::verify(&s.team.signed, &old_key, 0).unwrap();
    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    s.team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    s.team.signed = directory::sign(&s.team.listed, &successor.identity, Package::Core).unwrap();
    s.team.enrol(&successor);
    let recovery =
        RecoveryKey::recover_listed(&s.team.kit[0], &s.team.kit[2], &old_directory.recovery_public()).unwrap();
    let recovered = successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    assert_eq!(recovered.epochs, vec![1]);
    assert_eq!(recovered.refused, vec![(forged.name, kotev_sync::round::KEY_NOT_COMMITTED)]);
    assert!(!successor.holds_key(wp, 2), "the successor kept a key the rotation does not commit to");
}
