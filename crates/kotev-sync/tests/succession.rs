#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Replacing a lost or stolen Authority PC that is a tender's sequencer (UC-13), end to end
//! across four PCs on a shared folder, with two shares of the recovery kit.

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use common::{Team, scripted, shared_folder, team_on};
use kotev_crypto::directory::{self, DeviceStatus, DirectoryEntry};
use kotev_crypto::enrolment::{PinStore as _, RePin};
use kotev_crypto::envelope;
use kotev_crypto::recovery::RecoveryKey;
use kotev_domain::event::{CriticalFlagSet, DeadlineChanged, DocumentAdded, EventBody, TakeOver};
use kotev_domain::org::{Package, Role};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_domain::time::{Deadline, UtcMillis};
use kotev_sync::FolderTransport;
use kotev_testkit::fixtures::{id, sha, text, ts, tz};
use tempfile::TempDir;

fn team_with_the_scripted_tender() -> (TempDir, Arc<FolderTransport>, Team) {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    (dir, transport, team)
}

fn later(team: &Team, minutes: i64) -> UtcMillis {
    UtcMillis::new(team.world.now.get() + minutes * 60_000).unwrap()
}

/// The state that matters to the team, without the list of removed PCs the take-over adds.
fn tender_state(state: TenderState) -> TenderState {
    TenderState { removed_devices: BTreeSet::new(), ..state }
}

#[test]
fn uc_13_a_lost_sequencer_is_replaced_with_two_shares_and_the_thiefs_later_events_change_nothing_on_any_pc() {
    let (_dir, _transport, mut team) = team_with_the_scripted_tender();
    let wp = team.workpack_id();
    let (authority, bid_manager, hse, finance) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);

    // Before the loss, the Authority flags the tender critical.
    team.set_clocks(later(&team, 10));
    let flagged = team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    team.round(authority);
    let expected = tender_state(team.fold(bid_manager).state);
    let lost_at = later(&team, 20);

    // The PC is stolen. The thief moves the deadline a week earlier, and it counts while the
    // stolen PC is still the sequencer.
    team.set_clocks(later(&team, 30));
    let thief = team.peers.remove(&authority).unwrap();
    let earlier = Deadline { at: ts("2027-03-03T15:00:00Z"), tz: tz("Africa/Lagos") };
    let moved =
        EventBody::DeadlineChanged(DeadlineChanged { change_id: id(800), deadline: earlier, source_doc_id: None });
    let theft = team.write_on(&thief, moved);
    assert_eq!(thief.sync.push().stopped, None);
    for key in [bid_manager, hse, finance] {
        team.peer(key).pull(wp);
        assert_ne!(tender_state(team.fold(key).state), expected, "the thief's change counts until the take-over");
    }

    // The Authority key gets a new PC: a directory it signs, with the stolen PC inactive, which
    // every team PC pins once its key holder has confirmed the new code.
    let old_key = team.peer(bid_manager).store.pinned().unwrap().unwrap().authority;
    let old_directory = directory::verify(&team.signed, &old_key, 0).unwrap();
    let successor = team.new_pc(authority, id(301));
    team.deactivate(thief.device_id());
    team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    team.listed.serial += 1;
    team.signed = directory::sign(&team.listed, &successor.identity, Package::Core).unwrap();
    team.enrol(&successor);
    let code = team.authority_code();
    for key in [bid_manager, hse, finance] {
        team.peer(key).org.enrol(&team.signed, &code, RePin::Confirmed).unwrap();
    }

    // Two shares rebuild the recovery key, which gives back the tender's keys and proposes
    // what the stolen PC keeps: its last event before the loss.
    let recovery = RecoveryKey::recover_listed(&team.kit[0], &team.kit[2], &old_directory.recovery_public()).unwrap();
    assert_eq!(successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap().epochs, vec![1]);
    successor.pull(wp);
    let keep = successor.service.proposed_keep(wp, thief.device_id(), lost_at).unwrap();
    assert_eq!(keep, Some(flagged), "the stolen PC's last event before the loss");
    let take_over = successor
        .sync
        .take_over_removing(
            wp,
            &successor.actor(),
            TakeOver { from: thief.device_id(), keep, removed: BTreeSet::new() },
            &recovery,
        )
        .unwrap();
    drop(recovery);
    team.peers.insert(authority, successor);
    team.round(authority);

    let new_sequencer = team.peer(authority).device_id();
    for key in [authority, bid_manager, hse, finance] {
        let fold = team.fold(key);
        assert_eq!(fold.sequencer, Some(new_sequencer), "{key}: the successor is the sequencer");
        assert!(fold.applied().any(|e| e == take_over), "{key}: the take-over counts");
        assert!(fold.removed.contains(&theft), "{key}: the thief's change is gone");
        assert_eq!(tender_state(fold.state), expected, "{key}: the tender as it was before the theft");
    }

    // The thief writes on. Nothing it writes changes the tender on any PC.
    team.set_clocks(later(&team, 60));
    let flag_off = team.write_on(&thief, EventBody::CriticalFlagSet(CriticalFlagSet { critical: false }));
    assert_eq!(thief.sync.push().stopped, None);
    for key in [authority, bid_manager, hse, finance] {
        team.peer(key).pull(wp);
        let fold = team.fold(key);
        assert!(fold.removed.contains(&flag_off), "{key}: removed");
        assert_eq!(tender_state(fold.state), expected, "{key}: unchanged");
    }

    // The successor rotates the key, which the stolen PC is not granted, so it cannot read
    // what the team writes from then on.
    let successor = team.peer(authority);
    successor.sync.rotate_key(wp, &successor.actor(), BTreeSet::new()).unwrap();
    team.round(authority);
    team.set_clocks(later(&team, 70));
    let clarification = DocumentAdded {
        doc_id: id(7_100_000),
        file_name: text("Clarification 1.pdf"),
        sha256: sha(77),
        pages: Some(4),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    };
    let after = team.write(bid_manager, EventBody::DocumentAdded(clarification));
    team.round(bid_manager);
    let report = thief.pull(wp);
    let unread = kotev_app::ports::ObjectName::event(after);
    assert!(report.waiting.contains(&(unread, envelope::UNKNOWN_EPOCH)), "{report:?}");
}

/// Finding F2 of the unit 2b review, ported from `review_2b_race.rs`: the thief, still trusted
/// under the old Authority key, lists a second Authority device of its own, moves the deadline
/// and hands the sequencer to that puppet. The successor takes over from the sequencer of its
/// view, the puppet, keeping the stolen PC's last event before the loss, a spine event of an
/// earlier tenure: everything after it on the spine goes, with both PCs, on every PC.
#[test]
fn uc_13_a_take_over_keeping_the_stolen_pcs_last_event_cuts_its_hand_over_to_a_puppet_and_all_after_it() {
    use kotev_app::ports::{ObjectName, Transport as _};
    use kotev_crypto::DeviceIdentity;
    use kotev_domain::event::HandOver;

    let (_dir, transport, mut team) = team_with_the_scripted_tender();
    let wp = team.workpack_id();
    let (authority, bid_manager, hse, finance) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);

    team.set_clocks(later(&team, 10));
    let flagged = team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    team.round(authority);
    let expected = tender_state(team.fold(bid_manager).state);
    let lost_at = later(&team, 20);

    team.set_clocks(later(&team, 30));
    let thief = team.peers.remove(&authority).unwrap();
    let puppet = DeviceIdentity::generate(id(302), team.entropy.as_ref()).unwrap();
    team.listed.devices.push(DirectoryEntry {
        device: puppet.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Inactive,
    });
    team.listed.serial += 1;
    let thiefs_directory = directory::sign(&team.listed, &thief.identity, Package::Core).unwrap();
    thief.org.adopt(&thiefs_directory).unwrap();
    transport.put(wp, &ObjectName::directory(team.listed.serial), &thiefs_directory).unwrap();
    team.signed = thiefs_directory;
    let earlier = Deadline { at: ts("2027-03-03T15:00:00Z"), tz: tz("Africa/Lagos") };
    let moved =
        EventBody::DeadlineChanged(DeadlineChanged { change_id: id(800), deadline: earlier, source_doc_id: None });
    let theft = team.write_on(&thief, moved);
    let handed = thief.service.execute(wp, &thief.actor(), EventBody::HandOver(HandOver { to: puppet.device_id() }));
    let handed = handed.unwrap();
    assert_eq!(thief.sync.push().stopped, None);
    for key in [bid_manager, hse, finance] {
        let report = team.peer(key).pull(wp);
        assert!(report.refused.is_empty(), "{key}: {report:?}");
        assert_eq!(team.fold(key).sequencer, Some(puppet.device_id()), "{key}: the puppet holds the sequencer");
    }

    let old_key = team.peer(bid_manager).store.pinned().unwrap().unwrap().authority;
    let old_directory = directory::verify(&team.signed, &old_key, 0).unwrap();
    let successor = team.new_pc(authority, id(301));
    team.deactivate(thief.device_id());
    team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    team.listed.serial += 1;
    team.signed = directory::sign(&team.listed, &successor.identity, Package::Core).unwrap();
    team.enrol(&successor);
    let code = team.authority_code();
    for key in [bid_manager, hse, finance] {
        team.peer(key).org.enrol(&team.signed, &code, RePin::Confirmed).unwrap();
    }
    let recovery = RecoveryKey::recover_listed(&team.kit[0], &team.kit[2], &old_directory.recovery_public()).unwrap();
    successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    successor.pull(wp);
    let keep = successor.service.proposed_keep(wp, thief.device_id(), lost_at).unwrap();
    assert_eq!(keep, Some(flagged), "the stolen PC's last event before the loss");
    let from = successor.fold(wp).sequencer.unwrap();
    let take_over = successor
        .sync
        .take_over_removing(wp, &successor.actor(), TakeOver { from, keep, removed: BTreeSet::new() }, &recovery)
        .unwrap();
    drop(recovery);
    team.peers.insert(authority, successor);
    team.round(authority);

    let new_sequencer = team.peer(authority).device_id();
    for key in [authority, bid_manager, hse, finance] {
        let fold = team.fold(key);
        assert_eq!(fold.sequencer, Some(new_sequencer), "{key}: the successor is the sequencer");
        assert!(fold.applied().any(|e| e == take_over), "{key}: the take-over counts");
        assert!(fold.removed.contains(&theft) && fold.removed.contains(&handed), "{key}: the thief's acts are gone");
        assert!(fold.state.removed_devices.contains(&thief.device_id()), "{key}: the stolen PC is removed");
        assert!(fold.state.removed_devices.contains(&puppet.device_id()), "{key}: the puppet is removed");
        assert_eq!(tender_state(fold.state), expected, "{key}: the tender as it was before the theft");
    }
}

/// Finding F3 of the unit 2b review, ported from `review_2b_race.rs`: the thief sees the
/// successor's device in the new directory and, still the sequencer, rotates it out before the
/// successor's first pull. The rotation is after `keep`, so the take-over cuts it, and a removal
/// the take-over cuts does not count against its writer.
#[test]
fn uc_13_a_thief_that_rotates_the_successors_device_out_first_cannot_stop_the_take_over() {
    use kotev_domain::event::KeyEpochRotated;

    let (_dir, _transport, mut team) = team_with_the_scripted_tender();
    let wp = team.workpack_id();
    let (authority, bid_manager, hse, finance) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);

    team.set_clocks(later(&team, 10));
    let flagged = team.write(authority, EventBody::CriticalFlagSet(CriticalFlagSet { critical: true }));
    team.round(authority);
    let lost_at = later(&team, 20);

    team.set_clocks(later(&team, 30));
    let thief = team.peers.remove(&authority).unwrap();
    let old_key = team.peer(bid_manager).store.pinned().unwrap().unwrap().authority;
    let old_directory = directory::verify(&team.signed, &old_key, 0).unwrap();
    let successor = team.new_pc(authority, id(301));
    team.deactivate(thief.device_id());
    team.listed.devices.push(DirectoryEntry {
        device: successor.identity.public().unwrap(),
        key_id: authority,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    team.listed.serial += 1;
    team.signed = directory::sign(&team.listed, &successor.identity, Package::Core).unwrap();
    team.enrol(&successor);
    let code = team.authority_code();
    for key in [bid_manager, hse, finance] {
        team.peer(key).org.enrol(&team.signed, &code, RePin::Confirmed).unwrap();
    }

    // The honest software refuses a device its directory does not list, so the thief writes the
    // rotation through the service, as a modified client would, and uploads it.
    let removed = BTreeSet::from([successor.device_id()]);
    let rotation = thief.service.execute(
        wp,
        &thief.actor(),
        EventBody::KeyEpochRotated(KeyEpochRotated { new_epoch: 2, removed }),
    );
    let rotation = rotation.unwrap();
    assert_eq!(thief.sync.push().stopped, None);

    let recovery = RecoveryKey::recover_listed(&team.kit[0], &team.kit[2], &old_directory.recovery_public()).unwrap();
    successor.sync.recover_keys(wp, &recovery, &old_directory).unwrap();
    successor.pull(wp);
    assert!(successor.fold(wp).state.removed_devices.contains(&successor.device_id()), "the thief's rotation counts");
    let keep = successor.service.proposed_keep(wp, thief.device_id(), lost_at).unwrap();
    assert_eq!(keep, Some(flagged));
    let take_over = successor
        .sync
        .take_over_removing(
            wp,
            &successor.actor(),
            TakeOver { from: thief.device_id(), keep, removed: BTreeSet::new() },
            &recovery,
        )
        .unwrap();
    drop(recovery);
    team.peers.insert(authority, successor);
    team.round(authority);
    for key in [bid_manager, hse, finance] {
        team.peer(key).pull(wp);
    }
    let new_sequencer = team.peer(authority).device_id();
    for key in [authority, bid_manager, hse, finance] {
        let fold = team.fold(key);
        assert_eq!(fold.sequencer, Some(new_sequencer), "{key}: the successor is the sequencer");
        assert!(fold.applied().any(|e| e == take_over), "{key}: the take-over counts");
        assert!(fold.removed.contains(&rotation), "{key}: the thief's rotation is cut");
        assert!(!fold.state.removed_devices.contains(&new_sequencer), "{key}: the successor is not removed");
    }
}

/// Finding F9 of the unit 2b review, the ceremony path: the sequencer takes over from itself
/// with two shares of the recovery kit, keeping its spine tip, and every PC accepts it.
#[test]
fn f9_the_sequencer_re_anchors_with_two_shares_and_every_pc_accepts_it() {
    let (_dir, _transport, team) = team_with_the_scripted_tender();
    let wp = team.workpack_id();
    let (authority, bid_manager, hse, finance) =
        (team.world.authority, team.world.bid_manager, team.world.hse_lead, team.world.finance_lead);
    let pc = team.peer(authority);
    let tip = pc.fold(wp).spine.last().copied();
    let listed = pc.org.current().unwrap().recovery_public();
    let recovery = RecoveryKey::recover_listed(&team.kit[1], &team.kit[2], &listed).unwrap();
    let anchor = pc.sync.reanchor(wp, &pc.actor(), &recovery).unwrap();
    drop(recovery);
    team.round(authority);
    for key in [authority, bid_manager, hse, finance] {
        let fold = team.fold(key);
        assert_eq!(fold.sequencer, Some(pc.device_id()), "{key}: still the sequencer");
        assert_eq!(
            fold.spine.iter().rev().take(2).copied().collect::<Vec<_>>(),
            [Some(anchor), tip].map(Option::unwrap)
        );
        assert!(fold.state.removed_devices.is_empty(), "{key}: re-anchoring removes no PC");
    }
}
