#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! What one deletion or one overwrite in the shared folder still does after a few syncs:
//! findings F7 and F8 of the unit 2b review, and the directory and recovery grants it
//! suspected. Every PC that holds the right bytes puts them back, a PC that fetches bytes no
//! device signed for their name sets them aside, and the Authority's PC grants again a key
//! grant the folder lacks.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use common::{Team, scripted, shared_folder, team_on};
use kotev_app::ports::ObjectName;
use kotev_crypto::envelope;
use kotev_crypto::recovery::RecoveryKey;
use kotev_domain::event::{DocumentAdded, EventBody};
use kotev_domain::ids::KeyId;
use kotev_domain::tender::{DocKind, ReadabilityReport};
use kotev_sync::round::KEY_NOT_GRANTED;
use kotev_testkit::fixtures::{id, sha, text};
use tempfile::TempDir;

fn note(n: u8) -> EventBody {
    EventBody::DocumentAdded(DocumentAdded {
        doc_id: id(9_100_000 + u64::from(n)),
        file_name: text(&format!("Clarification {n}.pdf")),
        sha256: sha(90 + n),
        pages: Some(1),
        kind: DocKind::Annex,
        readability: ReadabilityReport::default(),
    })
}

fn stored(dir: &TempDir, team: &Team, name: &ObjectName) -> PathBuf {
    dir.path().join(team.workpack_id().to_string()).join(name.as_str())
}

fn sync_rounds(team: &Team, rounds: usize, away: &[KeyId]) {
    for _ in 0..rounds {
        for (key, peer) in team.peers.iter().filter(|(key, _)| !away.contains(key)) {
            assert_eq!(peer.sync.push().stopped, None, "{key}");
            peer.pull(team.workpack_id());
        }
    }
}

/// F7: the Authority rotates the tender key, and before the HSE lead's PC pulls someone deletes
/// that PC's grant once. The PC tells its key holder (N-17), the Authority's PC grants the key
/// again on its next sync, and the PC reads what the team wrote in the new epoch.
#[test]
fn f7_one_deleted_key_grant_is_reported_and_granted_again() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, authority, hse) = (team.workpack_id(), team.world.authority, team.world.hse_lead);
    let sequencer = team.peer(authority);
    sequencer.sync.rotate_key(wp, &sequencer.actor(), BTreeSet::new()).unwrap();
    assert_eq!(sequencer.sync.push().stopped, None);
    let grant = ObjectName::key_grant(2, team.peer(hse).device_id());
    fs::remove_file(stored(&dir, &team, &grant)).unwrap();

    team.peer(team.world.bid_manager).pull(wp);
    let written = team.write(team.world.bid_manager, note(1));
    assert_eq!(team.peer(team.world.bid_manager).sync.push().stopped, None);
    let report = team.peer(hse).pull(wp);
    assert_eq!(report.refused, vec![(grant.clone(), KEY_NOT_GRANTED)], "N-17: {report:?}");

    assert!(team.peer(authority).pull(wp).put_back.contains(&grant), "granted again");
    sync_rounds(&team, 2, &[]);
    assert!(team.fold(hse).applied().any(|e| e == written), "the HSE lead's PC takes the new event");
    assert_eq!(team.peer(hse).pull(wp).refused, Vec::new());
}

/// F8: the Bid Manager writes an event, and before the HSE lead's PC pulls someone overwrites
/// that file once. The first PC to fetch it sets the bytes aside, and the author's PC puts its
/// own envelope back.
#[test]
fn f8_one_overwritten_event_file_is_set_aside_and_put_back_whole() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, bid_manager, hse) = (team.workpack_id(), team.world.bid_manager, team.world.hse_lead);
    let written = team.write(bid_manager, note(2));
    assert_eq!(team.peer(bid_manager).sync.push().stopped, None);
    let file = stored(&dir, &team, &ObjectName::event(written));
    let original = fs::read(&file).unwrap();
    fs::write(&file, b"{}").unwrap();

    let report = team.peer(hse).pull(wp);
    assert_eq!(report.refused, vec![(ObjectName::event(written), envelope::MALFORMED)], "N-17 once");
    assert!(!file.exists(), "set aside");
    assert_eq!(team.peer(bid_manager).pull(wp).put_back, vec![ObjectName::event(written)]);
    assert_eq!(fs::read(&file).unwrap(), original, "the author's own bytes");
    let report = team.peer(hse).pull(wp);
    assert_eq!((report.stored, report.refused), (vec![written], Vec::new()));
    assert!(team.fold(hse).applied().any(|e| e == written));
}

/// Suspected in the unit 2b review: a deleted or overwritten directory froze every PC that had
/// not taken it. Any PC that holds it puts it back, so a PC behind it learns of it even while
/// the Authority's PC is away.
#[test]
fn a_deleted_or_overwritten_directory_is_put_back_by_a_pc_that_holds_it() {
    for overwrite in [false, true] {
        let (dir, transport) = shared_folder();
        let world = scripted();
        let mut team = team_on(world.clone(), &transport);
        team.replay(&world.events);
        let (wp, authority, bid_manager, hse) =
            (team.workpack_id(), team.world.authority, team.world.bid_manager, team.world.hse_lead);
        team.sign_directory();
        team.peer(authority).pull(wp);
        team.peer(hse).pull(wp);
        assert_eq!(team.peer(hse).org.current().unwrap().serial(), 2);
        let file = stored(&dir, &team, &ObjectName::directory(2));
        if overwrite {
            fs::write(&file, b"{}").unwrap();
        } else {
            fs::remove_file(&file).unwrap();
        }

        assert_eq!(team.peer(hse).pull(wp).put_back, vec![ObjectName::directory(2)], "overwrite {overwrite}");
        sync_rounds(&team, 1, &[authority]);
        assert_eq!(team.peer(bid_manager).org.current().unwrap().serial(), 2, "overwrite {overwrite}");
        assert_eq!(team.peer(bid_manager).pull(wp).refused, Vec::new());
    }
}

/// Suspected in the unit 2b review: a deleted or overwritten recovery grant left an epoch the
/// recovery kit could not reopen, found out only on the day the Authority's PC is lost. The
/// Authority's PC grants a missing slot again, and first takes out one that no device signed. It keeps no copy of that
/// one, because a kit that is no longer in force may still open it (ADR-0085).
#[test]
fn a_deleted_or_overwritten_recovery_grant_is_granted_again_before_the_kit_is_needed() {
    for overwrite in [false, true] {
        let (dir, transport) = shared_folder();
        let world = scripted();
        let team = team_on(world.clone(), &transport);
        team.replay(&world.events);
        let (wp, authority) = (team.workpack_id(), team.world.authority);
        let slot = ObjectName::recovery_grant(1);
        let file = stored(&dir, &team, &slot);
        if overwrite {
            fs::write(&file, b"{}").unwrap();
        } else {
            fs::remove_file(&file).unwrap();
        }

        assert!(team.peer(authority).pull(wp).put_back.contains(&slot), "overwrite {overwrite}");
        let names = fs::read_dir(file.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name());
        let kept: Vec<_> = names.filter(|name| name.to_string_lossy().starts_with(".set-aside")).collect();
        assert!(kept.is_empty(), "{kept:?}");
        let recovery = RecoveryKey::recover(&team.kit[0], &team.kit[1], &team.recovery_fingerprint).unwrap();
        let granted_under = team.peer(authority).org.current().unwrap();
        let new_pc = team.peer(team.world.bid_manager);
        let recovered = new_pc.sync.recover_keys(wp, &recovery, &granted_under).unwrap();
        assert_eq!((recovered.epochs, recovered.refused), (vec![1], Vec::new()), "overwrite {overwrite}");
    }
}
