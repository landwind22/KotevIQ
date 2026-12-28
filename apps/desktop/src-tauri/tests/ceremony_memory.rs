#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs::File;
use std::os::unix::fs::FileExt as _;

use common::{Pc, RECOVERY_SEED, Team, open_tender, sign_next};
use kotev_crypto::digest::sha256;
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_crypto::entropy::{Entropy as _, SeededEntropy};
use kotev_crypto::framing::Framed;
use kotev_crypto::readable;
use kotev_crypto::recovery::RecoveryShare;
use kotev_domain::event::{EventBody, OutcomeRecorded};
use kotev_domain::org::Role;
use kotev_domain::tender::Outcome;

const SCANNED: usize = 1 << 20;
const FRAMES_PAST_THE_SCANS_OWN: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
struct Found {
    secret: usize,
    bytes_below_the_caller: usize,
}

/// The rebuilt recovery key, the seed of its attesting key as `RecoveryKey::attest` derives it,
/// and the value of each share.
fn secrets(kit: &[RecoveryShare; 3]) -> Vec<Vec<u8>> {
    let mut key = [0u8; 32];
    SeededEntropy::new(RECOVERY_SEED).fill(&mut key).unwrap();
    let attesting = sha256(Framed::new("KotevIQ/recovery-key/attesting/v1", &[&key]).as_bytes());
    let shares = kit.iter().map(|share| {
        let raw = readable::decode::<33>("KotevIQ/recovery-share/v1", &share.to_printable()).unwrap();
        raw[1..].to_vec()
    });
    [key.to_vec(), attesting.to_vec()].into_iter().chain(shares).collect()
}

fn found_below(top: usize, needles: &[Vec<u8>]) -> Vec<Found> {
    let mut stack = vec![0u8; SCANNED];
    let start = top.checked_sub(SCANNED).unwrap();
    File::open("/proc/self/mem").unwrap().read_exact_at(&mut stack, u64::try_from(start).unwrap()).unwrap();
    let stack = &stack;
    needles
        .iter()
        .enumerate()
        .flat_map(|(secret, needle)| {
            stack
                .windows(needle.len())
                .enumerate()
                .filter(move |(_, w)| w == needle)
                .map(move |(at, _)| Found { secret, bytes_below_the_caller: SCANNED - at })
        })
        .collect()
}

#[inline(never)]
fn leave_on_the_stack(marker: &[u8; 32], depth: u8) {
    let frame = [depth; 1024];
    std::hint::black_box(&frame);
    if depth == 0 {
        let copy = *marker;
        std::hint::black_box(&copy);
    } else {
        leave_on_the_stack(marker, depth - 1);
    }
}

fn left_behind(needles: &[Vec<u8>], ceremony: impl FnOnce() + Send) -> Vec<Found> {
    std::thread::scope(|scope| {
        let run = std::thread::Builder::new().stack_size(8 * SCANNED).spawn_scoped(scope, || {
            let probe = 0u8;
            let top = std::ptr::from_ref(&probe).addr();
            let marker = [0x5a; 32];
            leave_on_the_stack(&marker, FRAMES_PAST_THE_SCANS_OWN);
            assert_ne!(found_below(top, &[marker.to_vec()]).len(), 0, "the scan sees what a frame below leaves");
            assert_eq!(found_below(top, needles), Vec::new(), "no secret before the ceremony");
            ceremony();
            found_below(top, needles)
        });
        run.unwrap().join().unwrap()
    })
}

#[test]
fn uc_13_and_fr_88_a_ceremony_leaves_no_copy_of_the_recovery_key_or_a_share_on_its_stack() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let needles = secrets(&team.kit);
    let authority = team.authority.app();

    let reanchor = left_behind(&needles, || {
        authority.reanchor(workpack_id, &team.kit[0], &team.kit[1]).unwrap();
    });
    assert_eq!(reanchor, Vec::new(), "a re-anchor left these");
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 3650 };
    authority.execute(workpack_id, EventBody::OutcomeRecorded(close)).unwrap();
    let early_shred = left_behind(&needles, || {
        authority.request_early_shred(workpack_id, &team.kit[2], &team.kit[1]).unwrap();
    });
    assert_eq!(early_shred, Vec::new(), "an early shred left these");
}

#[test]
fn uc_13_a_key_recovery_that_fails_with_the_folder_out_of_reach_leaves_no_copy_of_the_recovery_key_on_its_stack() {
    let mut team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let needles = secrets(&team.kit);
    let successor =
        Pc::new(team.root.path(), "successor", team.authority.key_id, Role::Authority, &team.workpack_dir, 5);
    team.listed.devices.iter_mut().for_each(|entry| entry.status = DeviceStatus::Inactive);
    team.listed.devices.push(DirectoryEntry {
        device: successor.app().device_public().unwrap(),
        key_id: successor.key_id,
        role: Role::Authority,
        status: DeviceStatus::Active,
    });
    sign_next(successor.app(), &mut team.listed);
    let old_code = team.authority.app().fingerprint_code().unwrap();
    std::fs::rename(&team.workpack_dir, team.root.path().join("share-not-mounted")).unwrap();

    let recover_keys = left_behind(&needles, || {
        let recovered =
            successor.app().recover_keys(workpack_id, &team.directory, &old_code, &team.kit[0], &team.kit[2]);
        assert!(recovered.is_err(), "the folder is out of reach");
    });
    assert_eq!(recover_keys, Vec::new(), "a failed key recovery left these");
}
