#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a panic is a failed assertion")]
//! The adversarial review of ADR-0046 to ADR-0051, finding 4: someone who can write the shared
//! folder, with no key and no role, plants an entry of the wrong kind (ADR-0054). Each test asserts
//! what the owner asked for; the review's proofs were red on 9cb5d88.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{Team, scripted, shared_folder, team_on};
use kotev_app::ports::{ObjectName, PortError, PortResult, Transport};
use kotev_domain::event::{CriticalFlagSet, EventBody};
use kotev_domain::ids::WorkpackId;
use kotev_domain::time::UtcMillis;
use kotev_sync::FolderTransport;
use kotev_sync::folder::{FOLDER_UNAVAILABLE, NOT_PLAIN};
use kotev_sync::round::KEY_NOT_GRANTED;
use kotev_testkit::fixtures::{event, workpack};

fn later(team: &Team, minutes: i64) -> UtcMillis {
    UtcMillis::new(team.world.now.get() + minutes * 60_000).unwrap()
}

fn flag() -> EventBody {
    EventBody::CriticalFlagSet(CriticalFlagSet { critical: true })
}

/// What was set aside in `dir`, by name.
fn set_aside_in(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with(".set-aside"))
        .collect();
    found.sort();
    found
}

/// Sonnet's proof: a folder at the name the next key grant takes. The listing skips anything but
/// a plain file, so the slot looked empty, the put met the folder, and the push stopped for good
/// with the rotation and everything queued behind it. The Authority's PC now sets the folder aside
/// as it does other damage (ADR-0042) and puts the grant, so the rotation leaves and the PC the
/// grant is for takes its key.
#[test]
fn r54_a_folder_planted_at_the_next_key_slot_is_set_aside_and_the_pc_it_is_for_takes_its_key() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, authority, hse) = (team.workpack_id(), world.authority, world.hse_lead);
    let slot = ObjectName::key_grant(2, team.peer(hse).device_id());
    let planted = dir.path().join(wp.to_string()).join(slot.as_str());
    fs::create_dir(&planted).unwrap();
    fs::write(planted.join("left.txt"), b"left by a folder writer").unwrap();

    let me = team.peer(authority);
    let rotated = me.sync.rotate_key(wp, &me.actor(), BTreeSet::new()).unwrap();
    let pushed = me.sync.push();
    assert_eq!((pushed.uploaded, pushed.stopped), (vec![rotated], None), "the rotation leaves at once");
    assert!(planted.is_file(), "the grant is a plain file under its name");
    let aside = set_aside_in(planted.parent().unwrap());
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(fs::read(aside[0].join("left.txt")).unwrap(), b"left by a folder writer", "moved, not deleted");

    let pc = team.peer(hse);
    assert_eq!(pc.pull(wp).refused, Vec::new());
    assert!(pc.holds_key(wp, 2), "the PC the grant is for holds the new key");
    team.set_clocks(later(&team, 10));
    let flagged = team.write(authority, flag());
    assert_eq!(team.round(authority)[&hse].stored, vec![flagged], "and reads what is sealed under it");
}

/// The same through `publish_directory`: a folder at the serial the Authority signs next, which
/// its PC publishes before the rotation that follows.
#[test]
fn r54_a_folder_planted_at_the_next_directory_serial_is_set_aside_and_every_pc_takes_that_directory() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let mut team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let wp = team.workpack_id();
    let serial = team.listed.serial + 1;
    let planted = dir.path().join(wp.to_string()).join(ObjectName::directory(serial).as_str());
    fs::create_dir(&planted).unwrap();

    team.sign_directory();
    let me = team.peer(world.authority);
    let rotated = me.sync.rotate_key(wp, &me.actor(), BTreeSet::new()).unwrap();
    let pushed = me.sync.push();
    assert_eq!((pushed.uploaded, pushed.stopped), (vec![rotated], None), "the rotation leaves at once");
    assert!(planted.is_file(), "the directory is a plain file under its name");
    assert_eq!(set_aside_in(planted.parent().unwrap()).len(), 1);
    for key in [world.bid_manager, world.hse_lead, world.finance_lead] {
        let pc = team.peer(key);
        assert_eq!(pc.pull(wp).refused, Vec::new(), "{key}");
        assert_eq!(pc.org.current().unwrap().serial(), serial, "{key} takes the new directory");
        assert!(pc.holds_key(wp, 2), "{key}");
    }
}

/// Fable's second proof, in a tender: a file where the `keys` folder belongs. The listing failed on
/// it, so no PC could pull the tender. Now the listing passes over it, every other object is
/// pulled, and the Authority's PC, granting the keys again, sets the file aside and makes the
/// folder again.
#[test]
fn r54_a_file_where_the_keys_folder_belongs_stops_no_pull_and_the_keys_are_granted_again() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, authority, hse) = (team.workpack_id(), world.authority, world.hse_lead);
    let pack = dir.path().join(wp.to_string());
    let grants: Vec<ObjectName> =
        transport.list(wp).unwrap().into_iter().filter(|name| name.as_str().starts_with("keys/")).collect();
    assert_ne!(grants, Vec::new());
    fs::remove_dir_all(pack.join("keys")).unwrap();
    fs::write(pack.join("keys"), b"a file where the keys folder was").unwrap();

    team.set_clocks(later(&team, 10));
    let flagged = team.write(authority, flag());
    assert_eq!(team.peer(authority).sync.push().stopped, None);
    let pulled = team.peer(hse).pull(wp);
    assert_eq!((pulled.stored, pulled.refused), (vec![flagged], Vec::new()), "the other objects are pulled");

    let mut put_back = team.peer(authority).pull(wp).put_back;
    put_back.sort();
    assert_eq!(put_back, grants, "the Authority's PC grants every slot again");
    assert!(pack.join("keys").is_dir());
    let aside = set_aside_in(&pack);
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(fs::read(&aside[0]).unwrap(), b"a file where the keys folder was", "moved, not deleted");
    for key in [world.bid_manager, hse, world.finance_lead] {
        assert_eq!(team.peer(key).pull(wp).refused, Vec::new(), "{key}");
    }
}

/// The folder as the Authority's PC reaches it when a put at some names fails: with [`NOT_PLAIN`]
/// when the operating system does not let it move what a folder writer left there, as the folder
/// transport's does, or with [`FOLDER_UNAVAILABLE`] when the folder stops answering.
struct Unmovable {
    inner: Arc<FolderTransport>,
    names: Vec<ObjectName>,
    refusal: PortError,
}

impl Transport for Unmovable {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()> {
        if self.names.contains(name) {
            return Err(self.refusal);
        }
        self.inner.put(workpack_id, name, bytes)
    }

    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>> {
        self.inner.list(workpack_id)
    }

    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>> {
        self.inner.get(workpack_id, name)
    }

    fn set_aside(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.inner.set_aside(workpack_id, name, seen)
    }

    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()> {
        self.inner.destroy(workpack_id, name, seen)
    }
}

/// An outage is the one failure at a key slot that still stops the push: the rotation waits in the
/// outbox, so no PC takes a rotation whose grants this PC could not try.
#[test]
fn r54_an_outage_at_a_key_slot_still_holds_the_rotation_back() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let (authority_device, hse_device) = (world.device(world.authority), world.device(world.hse_lead));
    let shared: Arc<dyn Transport> = transport.clone();
    let names = vec![ObjectName::key_grant(2, hse_device)];
    let unreachable = Unmovable { inner: transport.clone(), names, refusal: FOLDER_UNAVAILABLE };
    let unreachable: Arc<dyn Transport> = Arc::new(unreachable);
    let mut team = Team::new(world.clone(), move |identity| {
        if identity.device_id() == authority_device { unreachable.clone() } else { shared.clone() }
    });
    team.replay(&world.events);
    let wp = team.workpack_id();
    team.sign_directory();

    let me = team.peer(world.authority);
    me.sync.rotate_key(wp, &me.actor(), BTreeSet::new()).unwrap();
    let pushed = me.sync.push();
    assert_eq!((pushed.uploaded, pushed.stopped), (Vec::new(), Some(FOLDER_UNAVAILABLE)));
    assert!(!team.peer(world.bid_manager).holds_key(wp, 2), "no PC has taken the rotation");
}

/// Where the folder cannot clear a name, the push still goes: the other PCs take the rotation and
/// its key, and the name is reported on every pull, by the Authority's PC and by the PC that lacks
/// its key.
#[test]
fn r54_a_name_the_folder_cannot_clear_holds_the_rotation_back_from_no_pc_and_is_reported_on_every_pull() {
    let (_dir, transport) = shared_folder();
    let world = scripted();
    let (authority_device, hse_device) = (world.device(world.authority), world.device(world.hse_lead));
    let stuck = vec![ObjectName::key_grant(2, hse_device), ObjectName::directory(2)];
    let shared: Arc<dyn Transport> = transport.clone();
    let unmovable: Arc<dyn Transport> =
        Arc::new(Unmovable { inner: transport.clone(), names: stuck.clone(), refusal: NOT_PLAIN });
    let mut team = Team::new(world.clone(), move |identity| {
        if identity.device_id() == authority_device { unmovable.clone() } else { shared.clone() }
    });
    team.replay(&world.events);
    let wp = team.workpack_id();
    team.sign_directory();

    let me = team.peer(world.authority);
    let rotated = me.sync.rotate_key(wp, &me.actor(), BTreeSet::new()).unwrap();
    let pushed = me.sync.push();
    assert_eq!((pushed.uploaded, pushed.stopped), (vec![rotated], None), "the rotation leaves at once");
    for key in [world.bid_manager, world.finance_lead] {
        assert_eq!(team.peer(key).pull(wp).refused, Vec::new(), "{key}");
        assert!(team.peer(key).holds_key(wp, 2), "{key}");
    }
    let hse = team.peer(world.hse_lead);
    assert_eq!(hse.pull(wp).refused, vec![(ObjectName::key_grant(2, hse_device), KEY_NOT_GRANTED)]);
    let expected: BTreeMap<_, _> = stuck.iter().map(|name| (name.clone(), NOT_PLAIN)).collect();
    for _ in 0..2 {
        let refused: BTreeMap<_, _> = me.pull(wp).refused.into_iter().collect();
        assert_eq!(refused, expected, "on every pull of the Authority's PC");
    }
}

/// Each entry of the wrong kind that a put sets aside gets a name of its own, so a second one in
/// the same folder never takes the place of the first, and what each held stays in the folder.
#[test]
fn r54_two_entries_of_the_wrong_kind_set_aside_in_one_folder_are_both_kept() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let pack = workpack(5);
    let pack_dir = dir.path().join(pack.to_string());
    fs::create_dir_all(pack_dir.join("events")).unwrap();
    let names = [ObjectName::event(event(1)), ObjectName::event(event(2))];
    for (left, name) in names.iter().enumerate() {
        let planted = pack_dir.join(name.as_str());
        fs::create_dir(&planted).unwrap();
        fs::write(planted.join("left.txt"), left.to_string()).unwrap();
        folder.put(pack, name, b"event").unwrap();
    }
    let kept: BTreeSet<String> = set_aside_in(&pack_dir.join("events"))
        .iter()
        .map(|aside| fs::read_to_string(aside.join("left.txt")).unwrap())
        .collect();
    assert_eq!(kept, BTreeSet::from(["0".to_owned(), "1".to_owned()]));
    assert_eq!(folder.list(pack).unwrap().into_iter().collect::<BTreeSet<_>>(), BTreeSet::from(names));
}

/// The independent review of ADR-0054: a folder inside the Work Pack that this PC may not enter or
/// list. It is a refusal of that Work Pack and not an outage of the shared folder, so the sync
/// that meets it reports it at once and goes on with the other Work Packs.
#[cfg(unix)]
#[test]
fn r54_a_folder_of_the_work_pack_that_refuses_this_pc_is_a_refusal_and_not_an_outage() {
    use std::os::unix::fs::PermissionsExt as _;

    use kotev_app::AppError;
    use kotev_sync::folder::NO_ACCESS;

    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, hse_device) = (team.workpack_id(), world.device(world.hse_lead));
    let keys = dir.path().join(wp.to_string()).join("keys");
    fs::set_permissions(&keys, fs::Permissions::from_mode(0o000)).unwrap();
    // File modes do not bind root, so a run as root cannot close a folder and proves nothing here.
    if fs::read_dir(&keys).is_ok() {
        fs::set_permissions(&keys, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }

    let pulled = team.peer(world.hse_lead).sync.pull(wp).map(|report| report.stored);
    let listed = transport.list(wp);
    let put = transport.put(wp, &ObjectName::key_grant(9, hse_device), b"x");
    fs::set_permissions(&keys, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(pulled, Err(AppError::Port(NO_ACCESS)));
    assert_eq!((listed, put), (Err(NO_ACCESS), Err(NO_ACCESS)));

    // A Work Pack folder that this PC may not write lacks a kind folder.
    let read_only = dir.path().join(workpack(77).to_string());
    fs::create_dir(&read_only).unwrap();
    fs::set_permissions(&read_only, fs::Permissions::from_mode(0o555)).unwrap();
    let put = transport.put(workpack(77), &ObjectName::event(event(1)), b"x");
    fs::set_permissions(&read_only, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(put, Err(NO_ACCESS));

    // The shared folder itself out of this PC's reach is still an outage.
    let inner = dir.path().join("closed").join("shared");
    fs::create_dir_all(&inner).unwrap();
    fs::set_permissions(dir.path().join("closed"), fs::Permissions::from_mode(0o000)).unwrap();
    let opened = FolderTransport::new(inner).err();
    fs::set_permissions(dir.path().join("closed"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(opened, Some(FOLDER_UNAVAILABLE));

    // So is the shared folder that refuses a new Work Pack's folder: the share is read-only.
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let put = transport.put(workpack(78), &ObjectName::event(event(1)), b"x");
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(put, Err(FOLDER_UNAVAILABLE));
}

/// The second review of ADR-0054: a folder writer moves a kind folder away and back in a loop. A
/// listing that finds the folder gone between its check and its read lists nothing there, as for
/// a missing folder, and never takes the whole shared folder for out of reach. Unix only: on
/// Windows a folder that is being listed cannot be renamed.
#[cfg(unix)]
#[test]
fn r54_a_kind_folder_that_is_moved_away_while_it_is_listed_is_no_outage() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    let (dir, transport) = shared_folder();
    let wp = workpack(79);
    transport.put(wp, &ObjectName::event(event(1)), b"x").unwrap();
    let (here, away) = (dir.path().join(wp.to_string()).join("events"), dir.path().join("away"));
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let mover = thread::spawn(move || {
        while !stopped.load(Ordering::Relaxed) {
            fs::rename(&here, &away).unwrap();
            fs::rename(&away, &here).unwrap();
        }
    });
    let (mut outages, start) = (0, Instant::now());
    while start.elapsed() < Duration::from_secs(1) {
        outages += usize::from(transport.list(wp) == Err(FOLDER_UNAVAILABLE));
    }
    stop.store(true, Ordering::Relaxed);
    mover.join().unwrap();
    assert_eq!(outages, 0);
}

/// The independent review of ADR-0054: a put's temporary name carries the time, so folders planted
/// at the names that would follow one seen in the folder do not meet the next put.
#[test]
fn r54_entries_planted_at_the_temporary_names_that_would_follow_one_seen_stop_no_push() {
    let (dir, transport) = shared_folder();
    let world = scripted();
    let team = team_on(world.clone(), &transport);
    team.replay(&world.events);
    let (wp, hse) = (team.workpack_id(), world.hse_lead);
    let keys = dir.path().join(wp.to_string()).join("keys");
    for counter in 0..3_000 {
        fs::create_dir(keys.join(format!(".kotev-{}-{counter}.tmp", std::process::id()))).unwrap();
    }

    let me = team.peer(world.authority);
    let rotated = me.sync.rotate_key(wp, &me.actor(), BTreeSet::new()).unwrap();
    let pushed = me.sync.push();
    assert_eq!((pushed.uploaded, pushed.stopped), (vec![rotated], None));
    team.peer(hse).pull(wp);
    assert!(team.peer(hse).holds_key(wp, 2));
}

/// The independent review of ADR-0054: two PCs meet one planted entry at the same moment. The one
/// whose rename loses finds the name clear, and does not report an entry that is already gone.
/// Unix only: how Windows answers a rename that loses this race has not been run.
#[cfg(unix)]
#[test]
fn r54_two_pcs_that_set_one_entry_aside_at_once_both_find_the_name_clear() {
    use std::sync::Barrier;
    use std::thread;

    for plant_at_pack in [false, true] {
        for _ in 0..100 {
            let root = tempfile::tempdir().unwrap();
            let pack_id = workpack(9);
            let pack = root.path().join(pack_id.to_string());
            if plant_at_pack {
                fs::write(&pack, b"planted").unwrap();
            } else {
                fs::create_dir(&pack).unwrap();
                fs::write(pack.join("events"), b"planted").unwrap();
            }
            let barrier = Arc::new(Barrier::new(2));
            let both = [1, 2].map(|n| {
                let (barrier, folder) = (barrier.clone(), FolderTransport::new(root.path().to_path_buf()).unwrap());
                thread::spawn(move || {
                    barrier.wait();
                    folder.put(pack_id, &ObjectName::event(event(n)), b"x")
                })
            });
            let puts = both.map(|put| put.join().unwrap());
            assert!(!puts.contains(&Err(NOT_PLAIN)), "{puts:?}");
        }
    }
}
