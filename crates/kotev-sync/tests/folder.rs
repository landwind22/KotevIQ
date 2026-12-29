#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The shared-folder transport on a real directory.

use std::fs;

use kotev_app::ports::{ObjectName, Transport};
use kotev_crypto::directory::MAX_DIRECTORY_BYTES;
use kotev_crypto::envelope::MAX_ENVELOPE_BYTES;
use kotev_crypto::grant::MAX_GRANT_BYTES;
use kotev_domain::ids::{DeviceId, WorkpackId};
use kotev_sync::folder::{FOLDER_UNAVAILABLE, FolderTransport, OBJECT_EXISTS, OBJECT_MISSING, OBJECT_TOO_LARGE};
use kotev_testkit::fixtures::{event, id, version, workpack};

fn every_kind() -> [ObjectName; 5] {
    [
        ObjectName::directory(7),
        ObjectName::event(event(1)),
        ObjectName::key_grant(3, id::<DeviceId>(101)),
        ObjectName::recovery_grant(3),
        ObjectName::section_version(version(2)),
    ]
}

#[test]
fn objects_are_immutable_the_same_bytes_succeed_and_other_bytes_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let pack: WorkpackId = workpack(50);
    for name in every_kind() {
        folder.put(pack, &name, b"first").unwrap();
        assert_eq!(folder.put(pack, &name, b"first"), Ok(()), "{}", name.as_str());
        assert_eq!(folder.put(pack, &name, b"other"), Err(OBJECT_EXISTS), "{}", name.as_str());
        assert_eq!(folder.get(pack, &name).unwrap(), b"first");
        assert!(dir.path().join(pack.to_string()).join(name.as_str()).is_file(), "the path is the name");
    }
    let mut expected = every_kind().to_vec();
    expected.sort();
    assert_eq!(folder.list(pack).unwrap(), expected);
    assert_eq!(folder.list(workpack(51)).unwrap(), Vec::new(), "another Work Pack sees none of them");
    assert_eq!(folder.get(workpack(51), &every_kind()[0]), Err(OBJECT_MISSING));
    assert_eq!(folder.get(pack, &ObjectName::event(event(9))), Err(OBJECT_MISSING));
}

#[test]
fn a_missing_shared_folder_is_unavailable_and_never_created_on_the_local_disk() {
    let dir = tempfile::tempdir().unwrap();
    let share = dir.path().join("share");
    assert_eq!(FolderTransport::new(share.clone()).map(|_| ()), Err(FOLDER_UNAVAILABLE));

    fs::create_dir(&share).unwrap();
    let folder = FolderTransport::new(share.clone()).unwrap();
    fs::remove_dir(&share).unwrap();
    let name = ObjectName::event(event(1));
    assert_eq!(folder.put(workpack(50), &name, b"x"), Err(FOLDER_UNAVAILABLE));
    assert_eq!(folder.list(workpack(50)), Err(FOLDER_UNAVAILABLE));
    assert!(!share.exists(), "an unmounted share is not recreated");
}

#[test]
fn reads_and_writes_are_bounded_by_the_largest_object_of_the_kind() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let name = ObjectName::event(event(1));
    let oversized = vec![b' '; MAX_ENVELOPE_BYTES + 1];
    assert_eq!(folder.put(workpack(50), &name, &oversized), Err(OBJECT_TOO_LARGE));

    folder.put(workpack(50), &ObjectName::event(event(2)), b"x").unwrap();
    fs::write(dir.path().join(workpack(50).to_string()).join(name.as_str()), &oversized).unwrap();
    assert_eq!(folder.get(workpack(50), &name), Err(OBJECT_TOO_LARGE));
    // A section file may be larger than an envelope.
    let version = ObjectName::section_version(version(3));
    folder.put(workpack(50), &version, &oversized).unwrap();
    assert_eq!(folder.get(workpack(50), &version).unwrap().len(), oversized.len());
    // A key grant and a device directory are small, and are bounded as such.
    for (small, limit) in [
        (ObjectName::key_grant(1, id(101)), MAX_GRANT_BYTES),
        (ObjectName::recovery_grant(1), MAX_GRANT_BYTES),
        (ObjectName::directory(1), MAX_DIRECTORY_BYTES),
    ] {
        assert_eq!(
            folder.put(workpack(50), &small, &vec![b' '; limit + 1]),
            Err(OBJECT_TOO_LARGE),
            "{}",
            small.as_str()
        );
        let path = dir.path().join(workpack(50).to_string()).join(small.as_str());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![b' '; limit + 1]).unwrap();
        assert_eq!(folder.get(workpack(50), &small), Err(OBJECT_TOO_LARGE), "{}", small.as_str());
        fs::write(&path, vec![b' '; limit]).unwrap();
        assert_eq!(folder.get(workpack(50), &small).map(|bytes| bytes.len()), Ok(limit), "{}", small.as_str());
    }
}

#[cfg(unix)]
#[test]
fn c_19_a_hostile_listed_name_or_link_cannot_reach_outside_the_folder() {
    use std::os::unix::fs::symlink;

    use kotev_sync::folder::NOT_PLAIN;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.json");
    fs::write(&secret, b"a file the sync must never read").unwrap();
    // A file outside under an object's name, which a listing that followed a link would show.
    let version = ObjectName::section_version(version(3));
    let decoy = outside.path().join(version.as_str().trim_start_matches("objects/"));
    fs::write(&decoy, b"a file the sync must never list").unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let pack_id: WorkpackId = workpack(50);
    let real = ObjectName::event(event(1));
    folder.put(pack_id, &real, b"x").unwrap();
    let pack = dir.path().join(pack_id.to_string());
    let set_aside = |folder: &std::path::Path| -> Vec<std::path::PathBuf> {
        let entries = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
        entries.filter(|path| path.file_name().unwrap().to_string_lossy().starts_with(".set-aside")).collect()
    };

    // A link with a valid object name, and names that spell a way out.
    let linked = ObjectName::event(event(2));
    symlink(&secret, pack.join(linked.as_str())).unwrap();
    for hostile in ["..\\..\\secret.json", "..json", ".json"] {
        fs::write(pack.join("events").join(hostile), b"x").unwrap();
    }
    assert_eq!(folder.list(pack_id).unwrap(), vec![real.clone()]);
    assert_eq!(folder.get(pack_id, &linked), Err(NOT_PLAIN));
    // A put moves the link aside without following it, then writes the object in its place.
    assert_eq!(folder.put(pack_id, &linked, b"x"), Ok(()));
    assert_eq!(fs::read(&secret).unwrap(), b"a file the sync must never read", "never written through");
    assert!(fs::symlink_metadata(pack.join(linked.as_str())).unwrap().is_file());
    let aside = set_aside(&pack.join("events"));
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(fs::read_link(&aside[0]).unwrap(), secret, "the link itself is kept aside");

    // A whole kind folder replaced by a link to somewhere else.
    symlink(outside.path(), pack.join("objects")).unwrap();
    let mut listed = vec![real, linked];
    listed.sort();
    assert_eq!(folder.list(pack_id).unwrap(), listed, "the link is passed over, not followed");
    assert_eq!(folder.get(pack_id, &version), Err(NOT_PLAIN));
    assert_eq!(folder.put(pack_id, &version, b"x"), Ok(()));
    assert_eq!(folder.get(pack_id, &version).unwrap(), b"x");
    assert!(fs::symlink_metadata(pack.join("objects")).unwrap().is_dir(), "a folder in the link's place");
    assert_eq!(fs::read_link(&set_aside(&pack)[0]).unwrap(), outside.path());
    assert_eq!(fs::read(&decoy).unwrap(), b"a file the sync must never list");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 2, "nothing was written outside");
}

#[test]
fn adr_0085_a_destroyed_object_leaves_no_copy_and_other_bytes_stay() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let (pack, name) = (WorkpackId::from_bytes([7; 32]), ObjectName::recovery_grant(1));
    let files = || -> Vec<Vec<u8>> {
        let keys = dir.path().join(pack.to_string()).join("keys");
        std::fs::read_dir(keys).unwrap().map(|file| std::fs::read(file.unwrap().path()).unwrap()).collect()
    };
    folder.put(pack, &name, b"to the old kit").unwrap();
    folder.set_aside(pack, &name, b"to the old kit").unwrap();
    folder.put(pack, &name, b"to the old kit").unwrap();
    let keys = dir.path().join(pack.to_string()).join("keys");
    fs::hard_link(keys.join("1-recovery.json"), keys.join(".kotev-7-0-1.tmp")).unwrap();
    fs::write(keys.join(".kotev-7-1-2.tmp"), b"to the old kit, sealed once more").unwrap();
    // Damaged on the way, set aside for that, and granted again. The old kit still opens it.
    folder.set_aside(pack, &name, b"to the old kit").unwrap();
    folder.put(pack, &name, b"to the old kit\n").unwrap();
    folder.set_aside(pack, &name, b"to the old kit\n").unwrap();
    folder.put(pack, &name, b"to the old kit").unwrap();
    let next = ObjectName::recovery_grant(2);
    folder.put(pack, &next, b"of another key").unwrap();
    folder.set_aside(pack, &next, b"of another key").unwrap();
    assert_eq!(folder.destroy(pack, &name, b"to the old kit"), Ok(()));
    assert_eq!(files(), [b"of another key"], "nor a damaged one, nor what a put left when it was cut short");
    fs::remove_file(fs::read_dir(&keys).unwrap().next().unwrap().unwrap().path()).unwrap();
    folder.put(pack, &name, b"to the new kit").unwrap();
    assert_eq!(folder.destroy(pack, &name, b"to the old kit"), Ok(()), "again, for the bytes that are gone");
    assert_eq!(files(), [b"to the new kit"]);
}

/// Whatever lies under a temporary name, nothing reads it, so nothing there can hold the deletion up.
#[cfg(unix)]
#[test]
fn adr_0085_a_left_over_goes_whatever_it_is_and_a_pipe_holds_nothing_up() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::process::Command;

    use kotev_sync::folder::NOT_PLAIN;
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let (pack, name) = (WorkpackId::from_bytes([7; 32]), ObjectName::recovery_grant(1));
    folder.put(pack, &name, b"to the old kit").unwrap();
    let keys = dir.path().join(pack.to_string()).join("keys");
    let pipe = |file: &str| assert!(Command::new("mkfifo").arg(keys.join(file)).status().unwrap().success());
    let elsewhere = dir.path().join("elsewhere");
    fs::write(&elsewhere, b"not ours").unwrap();
    symlink(&elsewhere, keys.join(".kotev-7-0-1.tmp")).unwrap();
    pipe(".kotev-7-0-2.tmp");
    fs::write(keys.join(".kotev-7-0-3.tmp"), b"to the old kit").unwrap();
    fs::set_permissions(keys.join(".kotev-7-0-3.tmp"), fs::Permissions::from_mode(0o000)).unwrap();
    let folders = [".kotev-7-0-4.tmp", ".set-aside.1-recovery.json.0"];
    for name in folders {
        fs::create_dir(keys.join(name)).unwrap();
    }
    assert_eq!(folder.destroy(pack, &name, b"to the old kit"), Ok(()));
    let mut left: Vec<_> = fs::read_dir(&keys).unwrap().map(|file| file.unwrap().file_name()).collect();
    left.sort();
    assert_eq!(left, folders, "a folder holds no key");
    assert_eq!(fs::read(&elsewhere).unwrap(), b"not ours", "the link went and not its target");

    pipe("1-recovery.json");
    assert_eq!(folder.get(pack, &name), Err(NOT_PLAIN), "at once, and not when somebody writes to the pipe");
}

/// ADR-0048: a set-aside file is named by its slot and its bytes, so bytes set aside again, by this PC or
/// another, leave one file, and two PCs never collide on a name.
#[test]
fn the_same_bytes_set_aside_twice_leave_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let pack = workpack(5);
    let name = ObjectName::directory(2);
    for bytes in [&b"swapped in"[..], b"swapped in", b"swapped in again"] {
        folder.put(pack, &name, bytes).unwrap();
        folder.set_aside(pack, &name, bytes).unwrap();
    }
    let set_aside = std::fs::read_dir(dir.path().join(pack.to_string()).join("directory"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".set-aside"))
        .count();
    assert_eq!(set_aside, 2, "one file for each set of bytes");
    assert!(!folder.list(pack).unwrap().contains(&name));
}

#[test]
fn set_aside_takes_a_damaged_file_out_of_the_listing_only_while_it_holds_the_bytes_seen() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let pack: WorkpackId = workpack(52);
    for name in every_kind() {
        folder.put(pack, &name, b"damaged").unwrap();
        assert_eq!(folder.set_aside(pack, &name, b"other"), Ok(()), "{}", name.as_str());
        assert_eq!(folder.get(pack, &name).unwrap(), b"damaged", "other bytes than seen stay");
        assert_eq!(folder.set_aside(pack, &name, b"damaged"), Ok(()));
        assert_eq!(folder.get(pack, &name), Err(OBJECT_MISSING));
        assert_eq!(folder.set_aside(pack, &name, b"damaged"), Ok(()), "again, the name is already gone");
        folder.put(pack, &name, b"whole").unwrap();
        assert_eq!(folder.get(pack, &name).unwrap(), b"whole", "the right bytes go back under the name");
    }
    let mut expected = every_kind().to_vec();
    expected.sort();
    assert_eq!(folder.list(pack).unwrap(), expected, "what was set aside is not listed");
    let kept = fs::read_dir(dir.path().join(pack.to_string()).join("events")).unwrap().count();
    assert_eq!(kept, 2, "the damaged file is kept beside the whole one");
}

#[cfg(unix)]
#[test]
fn a_parent_folder_swapped_for_a_symlink_does_not_yield_the_outside_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let pack = workpack(50);
    let name = ObjectName::event(event(1));
    folder.put(pack, &name, b"inside").unwrap();
    let events = dir.path().join(pack.to_string()).join("events");
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let file_name = events.join(name.as_str().rsplit('/').next().unwrap());
    let stored_name = file_name.file_name().unwrap();
    fs::write(outside.join(stored_name), b"outside-bytes").unwrap();
    fs::remove_dir_all(&events).unwrap();
    std::os::unix::fs::symlink(&outside, &events).unwrap();
    assert_ne!(folder.get(pack, &name).ok().as_deref(), Some(b"outside-bytes".as_slice()));
}

#[cfg(unix)]
#[test]
fn a_parent_folder_swapped_for_a_symlink_does_not_receive_a_put() {
    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let pack = workpack(50);
    folder.put(pack, &ObjectName::event(event(1)), b"inside").unwrap();
    let events = dir.path().join(pack.to_string()).join("events");
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::remove_dir_all(&events).unwrap();
    std::os::unix::fs::symlink(&outside, &events).unwrap();
    let second = ObjectName::event(event(2));
    let _ = folder.put(pack, &second, b"planted");
    let planted = second.as_str().rsplit('/').next().unwrap();
    assert!(!outside.join(planted).exists(), "a put must not write through a swapped parent");
}

/// Whoever can write to the shared folder swaps the folder of keys, or the whole Work Pack, for a link while a deletion
/// runs. The deletion takes every file it does not know, so it must never look behind the link.
#[cfg(unix)]
#[test]
fn a_keys_folder_swapped_for_a_link_while_a_deletion_runs_costs_no_file_behind_the_link() {
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicBool, Ordering};

    let (dir, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let precious = outside.path().join("keys/precious.docx");
    fs::create_dir(outside.path().join("keys")).unwrap();
    fs::write(&precious, b"not of the Work Pack").unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let id: WorkpackId = workpack(50);
    let pack = dir.path().join(id.to_string());
    folder.put(id, &ObjectName::recovery_grant(1), b"sealed").unwrap();
    let away = dir.path().join("away");
    let swap = |swapped: &std::path::Path, target: &std::path::Path| {
        fs::rename(swapped, &away)?;
        symlink(target, swapped)?;
        fs::remove_file(swapped)?;
        fs::rename(&away, swapped)
    };
    for (swapped, target) in [(pack.join("keys"), outside.path().join("keys")), (pack, outside.path().to_path_buf())] {
        let over = AtomicBool::new(false);
        let outcome = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    if swap(&swapped, &target).is_err() {
                        break;
                    }
                }
            });
            let mut outcome = Ok(());
            for _ in 0..5_000 {
                outcome = outcome.and(folder.destroy_unlisted_keys(id));
            }
            over.store(true, Ordering::Relaxed);
            outcome
        });
        assert!(precious.exists(), "through {}", swapped.display());
        assert_eq!(outcome, Ok(()), "a folder that is gone or a link holds no key of the tender");
    }
}

/// A virus scanner or the folder's own client can hold an object open for itself. The next sync reads it.
#[cfg(windows)]
#[test]
fn adr_0085_an_object_that_another_program_holds_open_is_away_and_not_damaged() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let folder = FolderTransport::new(dir.path().to_path_buf()).unwrap();
    let (pack, name): (WorkpackId, _) = (workpack(50), ObjectName::event(event(1)));
    folder.put(pack, &name, b"sealed").unwrap();
    let path = dir.path().join(pack.to_string()).join(name.as_str());
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();
    assert_eq!(folder.get(pack, &name), Err(FOLDER_UNAVAILABLE));
    drop(held);
    assert_eq!(folder.get(pack, &name).unwrap(), b"sealed");
}
