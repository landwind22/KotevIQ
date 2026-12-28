#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic is a failed assertion")]
//! The independent review of ADR-0041 across four PCs (ADR-0044). Each test asserts what the
//! owner's rule needs (ADR-0031: nothing the thief writes after the loss changes anything on any
//! PC).

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use common::{Peer, Team, scripted, shared_folder, team_on};
use kotev_app::ports::{ObjectName, Transport as _, WorkPackStore as _};
use kotev_crypto::directory::{self, DeviceStatus, DirectoryEntry, VerifiedDirectory};
use kotev_crypto::enrolment::{PinStore as _, RePin};
use kotev_crypto::entropy::SeededEntropy;
use kotev_crypto::recovery::RecoveryKey;
use kotev_crypto::vault::KeyVault as _;
use kotev_crypto::{ContentKeyId, rotation};
use kotev_domain::event::{
    CriticalFlagSet, DocumentAdded, EventBody, OutcomeRecorded, ShredConfirmed, ShredReason, TakeOver,
    TenderShredRequested,
};
use kotev_domain::ids::{DeviceId, EventId, KeyId};
use kotev_domain::org::{Package, Role};
use kotev_domain::tender::{DocKind, Outcome, ReadabilityReport};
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
    _dir: TempDir,
    transport: Arc<FolderTransport>,
    team: Team,
    thief: Peer,
    flagged: EventId,
    lost_at: UtcMillis,
}

/// The scripted tender; the Authority flags it at minute 10, its PC is stolen at minute 20, and
/// from minute 30 the thief holds the sequencer and the pinned Authority key.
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
    Scene { _dir: dir, transport, team, thief, flagged, lost_at }
}

/// The thief lists a puppet PC under the Authority key it holds, publishes that directory in the
/// Work Pack and grants the puppet the tender's current key, with the honest software.
fn list_puppet(s: &mut Scene, key: KeyId, role: Role) -> Peer {
    let wp = s.team.workpack_id();
    let puppet = s.team.new_pc(key, id(303));
    s.team.listed.devices.push(DirectoryEntry {
        device: puppet.identity.public().unwrap(),
        key_id: key,
        role,
        status: DeviceStatus::Active,
    });
    s.team.listed.serial += 1;
    let signed = directory::sign(&s.team.listed, &s.thief.identity, Package::Core).unwrap();
    s.thief.org.adopt(&signed).unwrap();
    s.transport.put(wp, &ObjectName::directory(s.team.listed.serial), &signed).unwrap();
    s.team.signed.clone_from(&signed);
    let code = directory::claimed_authority(&signed).unwrap().fingerprint_code();
    puppet.org.enrol(&signed, &code, RePin::Refuse).unwrap();
    let epoch = s.thief.fold(wp).state.tender.unwrap().key_epoch;
    s.thief.sync.deliver_keys(wp, epoch).unwrap();
    puppet.clock.set(later(&s.team, 30));
    puppet.pull(wp);
    puppet
}

/// The ceremony of the UC-13 tests: a new PC for the Authority key, a directory it signs with the
/// stolen PC (and each `also` PC) inactive, a re-pin on every team PC, two shares, the keys back,
/// and a take-over from the sequencer of the successor's view keeping the stolen PC's last event
/// before the loss and removing the PCs the bid manager's PC, which synced before the loss,
/// proposes (ADR-0048) and the person confirms. Then the successor rotates the key, removing
/// every inactive PC named. Returns what the bid manager's PC proposed to remove or review.
fn take_over(s: &mut Scene, also: &[DeviceId]) -> BTreeSet<DeviceId> {
    let wp = s.team.workpack_id();
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    let old_key = s.team.peer(bm).store.pinned().unwrap().unwrap().authority;
    let old_directory: VerifiedDirectory = directory::verify(&s.team.signed, &old_key, 0).unwrap();
    let successor = s.team.new_pc(authority, id(301));
    s.team.deactivate(s.thief.device_id());
    for d in also {
        s.team.deactivate(*d);
    }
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
    let kotev_app::TakeOverProposal { keep, removed, review } = proposal.unwrap();
    let keep = keep.known().unwrap();
    assert_eq!(keep, Some(s.flagged), "the stolen PC's last event before the loss");
    let from = successor.fold(wp).sequencer.unwrap();
    assert_eq!(removed, BTreeSet::from([s.thief.device_id()]), "the stolen PC is proposed");
    // The person removes every PC to review that nobody in the team recognises.
    let proposed: BTreeSet<DeviceId> = removed.into_iter().chain(review).collect();
    assert!(proposed.iter().all(|d| *d == s.thief.device_id() || also.contains(d)), "no honest PC: {proposed:?}");
    let removed = proposed.iter().chain(also).copied().collect();
    let body = TakeOver { from, keep, removed };
    let take_over = successor.sync.take_over_removing(wp, &successor.actor(), body, &recovery).unwrap();
    drop(recovery);
    s.team.peers.insert(authority, successor);
    s.team.set_clocks(later(&s.team, 40));
    s.team.round(authority);
    let successor = s.team.peer(authority);
    let removed: BTreeSet<_> = std::iter::once(s.thief.device_id()).chain(also.iter().copied()).collect();
    successor.sync.rotate_key(wp, &successor.actor(), removed).unwrap();
    s.team.round(authority);
    for key in [authority, bm, hse, fin] {
        let fold = s.team.fold(key);
        assert_eq!(fold.sequencer, Some(s.team.peer(authority).device_id()), "{key}: the successor is the sequencer");
        assert!(fold.applied().any(|e| e == take_over), "{key}: the take-over counts");
    }
    proposed
}

/// K1. The thief rotates the key as the sequencer, with the honest software. The take-over cuts
/// that rotation, so the tender's epoch goes back to 1. Every PC already holds the thief's
/// epoch-2 key (the successor through the recovery grant), so the successor's rotation skips 2
/// and makes a key for 3, which the stolen PC is never granted.
#[test]
fn k1_after_a_take_over_cut_the_thiefs_rotation_the_successors_rotation_skips_its_epoch() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let (bm, hse, fin) = (s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    let rotation = s.thief.sync.rotate_key(wp, &s.thief.actor(), BTreeSet::new()).unwrap();
    assert_eq!(s.thief.sync.push().stopped, None);
    for key in [bm, hse, fin] {
        s.team.peer(key).pull(wp);
        assert!(s.team.peer(key).holds_key(wp, 2), "{key} holds the thief's epoch-2 key");
    }
    take_over(&mut s, &[]);
    let authority = s.team.world.authority;
    for key in [authority, bm, hse, fin] {
        let fold = s.team.fold(key);
        assert!(fold.removed.contains(&rotation), "{key}: the thief's rotation is cut");
        assert_eq!(fold.state.tender.unwrap().key_epoch, 3, "{key}: the successor's rotation skips epoch 2");
    }
    s.team.set_clocks(later(&s.team, 70));
    let after = s.team.write(bm, doc(1));
    s.team.round(bm);
    s.thief.pull(wp);
    let read = s.thief.store.events(wp).unwrap().iter().any(|e| e.meta.event_id == after);
    assert!(!read, "the stolen PC opened the bid manager's document written after the successor's rotation");
    assert!(!s.thief.holds_key(wp, 3), "the stolen PC holds the key of the successor's epoch");
    for key in [bm, hse, fin] {
        assert!(s.team.peer(key).holds_key(wp, 3), "{key} holds the successor's new key");
    }
}

/// S1. The thief lists a puppet member under the pinned Authority key. The team takes over, re-pins
/// and rotates the puppet and the stolen PC out. Later the thief, which never pulled the take-over,
/// closes the tender with zero retention and asks for the retention shred; the puppet confirms. No
/// share was used. Only the PC that wrote the tender's creation confirms a retention shred, so no
/// PC purges.
#[test]
fn s1_a_thiefs_zero_day_shred_confirmed_by_a_puppet_it_listed_purges_no_pc() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let puppet = list_puppet(&mut s, id(9_001), Role::DepartmentLead);
    let (authority, bm, hse, fin) =
        (s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead);
    for key in [bm, hse, fin] {
        let report = s.team.peer(key).pull(wp);
        assert!(
            report.refused.is_empty() && report.waiting.is_empty(),
            "{key} adopts the thief's directory: {report:?}"
        );
    }
    take_over(&mut s, &[puppet.device_id()]);
    for key in [authority, bm, hse, fin] {
        assert!(s.team.fold(key).state.removed_devices.contains(&puppet.device_id()), "{key}: the puppet is out");
    }

    s.thief.clock.set(later(&s.team, 600));
    let closed = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 0 };
    s.thief.service.execute(wp, &s.thief.actor(), EventBody::OutcomeRecorded(closed)).unwrap();
    s.thief.clock.set(later(&s.team, 601));
    let request = s
        .thief
        .service
        .execute(
            wp,
            &s.thief.actor(),
            EventBody::TenderShredRequested(TenderShredRequested { reason: ShredReason::RetentionReached }),
        )
        .unwrap();
    assert_eq!(s.thief.sync.push().stopped, None);
    s.team.set_clocks(later(&s.team, 601));
    for key in [authority, bm, hse, fin] {
        s.team.peer(key).pull(wp);
        assert!(
            s.team.peer(key).store.shredded(wp).unwrap().is_none(),
            "{key}: control, the request alone purges nothing"
        );
        let confirmed = s.team.peer(key).service.confirm_retention_shred(wp, &s.team.peer(key).actor());
        assert!(confirmed.is_err(), "{key}: honest software never confirms the thief's request");
    }
    puppet.clock.set(later(&s.team, 602));
    puppet.pull(wp);
    puppet.service.execute(wp, &puppet.actor(), EventBody::ShredConfirmed(ShredConfirmed { request })).unwrap();
    assert_eq!(puppet.sync.push().stopped, None);

    s.team.set_clocks(later(&s.team, 603));
    let mut purged = Vec::new();
    for key in [authority, bm, hse, fin] {
        s.team.peer(key).pull(wp);
        if s.team.peer(key).store.shredded(wp).unwrap().is_some() {
            purged.push(key);
        }
    }
    assert!(purged.is_empty(), "PCs that purged the tender with no share used: {purged:?}");
}

/// P1. The puppet member adds a document after the loss. The successor's software proposes to
/// remove it with the take-over, and the document counts on no PC.
#[test]
fn p1_a_take_over_removes_the_puppet_member_its_software_proposed_with_its_document() {
    let mut s = stolen();
    let puppet = list_puppet(&mut s, id(9_001), Role::DepartmentLead);
    let added = s.team.write_on(&puppet, doc(2));
    assert_eq!(puppet.sync.push().stopped, None);
    let proposed = take_over(&mut s, &[puppet.device_id()]);
    assert!(proposed.contains(&puppet.device_id()), "the team PC's proposal names the puppet");
    let mut counted = Vec::new();
    for key in [s.team.world.authority, s.team.world.bid_manager, s.team.world.hse_lead, s.team.world.finance_lead] {
        if s.team.fold(key).applied().any(|e| e == added) {
            counted.push(key);
        }
    }
    assert!(counted.is_empty(), "PCs on which the puppet's document written after the loss counts: {counted:?}");
}

/// K2 and the K1 variant, suspected in the review: a rotation whose grants reached the folder
/// but whose event was lost leaves an epoch that only key grants name, and a recovery grant can
/// leave a key in this PC's vault for an epoch no event names. The next rotation skips both, so
/// its fresh key fills fresh grant slots and every PC takes it.
#[test]
fn k2_a_rotation_skips_an_epoch_that_only_key_grants_or_this_pcs_vault_used() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let (authority, bm) = (team.world.authority, team.world.bid_manager);
    let pc = team.peer(authority);
    let granted_only = ObjectName::key_grant(2, team.peer(bm).device_id());
    transport.put(wp, &granted_only, b"the grant of a rotation whose event was lost").unwrap();
    let current = pc.store.load(ContentKeyId { workpack_id: wp, epoch: 1 }).unwrap().unwrap();
    let foreign = rotation::rotate(&current, 3, &pc.org.current().unwrap(), BTreeSet::new(), &SeededEntropy::new(9));
    pc.store.store(&foreign.unwrap().next_key).unwrap();

    pc.sync.rotate_key(wp, &pc.actor(), BTreeSet::new()).unwrap();
    team.round(authority);
    for key in [authority, bm] {
        assert_eq!(team.fold(key).state.tender.unwrap().key_epoch, 4, "{key}: epochs 2 and 3 are skipped");
    }
    assert!(team.peer(bm).holds_key(wp, 4), "the bid manager takes the fresh key");
}

/// ADR-0048: the take-over proposal pulls first. The bid manager's PC last synced before the thief
/// listed a puppet. Asked for the proposal, it takes the thief's directory, first sees the puppet
/// after the loss, and names it among the PCs to review.
#[test]
fn a_take_over_proposal_pulls_first_so_a_puppet_listed_since_the_last_sync_is_in_it() {
    let mut s = stolen();
    let wp = s.team.workpack_id();
    let bm = s.team.world.bid_manager;
    let puppet = list_puppet(&mut s, id(9_001), Role::DepartmentLead);
    let proposal = s.team.peer(bm).sync.take_over_proposal(wp, s.thief.device_id(), s.lost_at, id(301)).unwrap();
    assert!(proposal.review.contains(&puppet.device_id()), "{proposal:?}");
    assert_eq!(proposal.keep, kotev_app::ProposedKeep::Event(s.flagged));
}
