#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::collections::BTreeSet;
use std::fs::File;
use std::sync::{Arc, Barrier};
use std::time::{Duration, UNIX_EPOCH};

use kotev_domain::ids::WorkpackId;
use kotev_testkit::fixtures::{event, id, version};
use kotev_workpack_api::{FsStore, IndexEntry, MemoryStore, ObjectName, Put, Store};

const NOW: u64 = 1_795_262_190_981;

fn wp(n: u64) -> WorkpackId {
    kotev_testkit::fixtures::workpack(n)
}

fn stored_at(entries: &[IndexEntry]) -> Vec<u64> {
    entries.iter().map(|entry| entry.stored_at).collect()
}

/// The rules every store keeps, whatever holds the bytes.
fn keeps_the_store_contract(store: &dyn Store) {
    let (a, b, c) =
        (ObjectName::Event(event(1)), ObjectName::SectionVersion(version(2)), ObjectName::RecoveryGrant { epoch: 1 });

    assert_eq!(store.get(wp(50), a).unwrap(), None);
    assert_eq!(store.put(wp(50), a, b"first", NOW).unwrap(), Put::Created);
    assert_eq!(store.put(wp(50), a, b"first", NOW + 9).unwrap(), Put::AlreadyStored);
    assert_eq!(store.put(wp(50), a, b"other", NOW + 9).unwrap(), Put::Conflict);
    assert_eq!(store.get(wp(50), a).unwrap().as_deref(), Some(&b"first"[..]));
    assert_eq!((store.size(wp(50), a).unwrap(), store.size(wp(50), b).unwrap()), (Some(5), None));

    // The clock stands still and then goes back; stored_at still grows in storing order.
    assert_eq!(store.put(wp(50), b, b"22", NOW).unwrap(), Put::Created);
    assert_eq!(store.put(wp(50), c, b"333", NOW - 60_000).unwrap(), Put::Created);
    let all = store.index(wp(50), None, 10).unwrap();
    assert_eq!(all.iter().map(|entry| (entry.name, entry.size)).collect::<Vec<_>>(), [(a, 5), (b, 2), (c, 3)]);
    assert_eq!(stored_at(&all), [NOW, NOW + 1, NOW + 2]);
    assert_eq!(store.index(wp(50), Some(NOW), 10).unwrap(), all[1..]);
    assert_eq!(store.index(wp(50), None, 2).unwrap(), all[..2]);
    assert_eq!(store.index(wp(50), Some(NOW + 2), 10).unwrap(), []);

    // Work Packs are separate namespaces.
    assert_eq!(store.get(wp(51), a).unwrap(), None);
    assert_eq!(store.put(wp(51), a, b"theirs", NOW).unwrap(), Put::Created);

    let grant = ObjectName::KeyGrant { epoch: 1, device_id: id(103) };
    assert_eq!(store.put(wp(51), grant, b"wrong key", NOW).unwrap(), Put::Created);
    store.set_aside(wp(51), grant, b"other key").unwrap();
    assert_eq!(store.get(wp(51), grant).unwrap().as_deref(), Some(&b"wrong key"[..]));
    store.set_aside(wp(51), grant, b"wrong key").unwrap();
    store.set_aside(wp(51), grant, b"wrong key").unwrap();
    assert_eq!(store.get(wp(51), grant).unwrap(), None);
    assert_eq!(store.index(wp(51), None, 10).unwrap().iter().map(|entry| entry.name).collect::<Vec<_>>(), [a]);
    assert_eq!(store.put(wp(51), grant, b"right key", NOW).unwrap(), Put::Created);
    assert_eq!(store.get(wp(51), grant).unwrap().as_deref(), Some(&b"right key"[..]));

    store.delete(wp(50)).unwrap();
    assert_eq!(store.get(wp(50), a).unwrap(), None);
    assert_eq!(store.index(wp(50), None, 10).unwrap(), []);
    assert_eq!(store.put(wp(50), a, b"first", NOW).unwrap(), Put::WorkpackDeleted);
    assert_eq!(store.get(wp(50), a).unwrap(), None, "a refused put stores nothing");
    store.delete(wp(50)).unwrap();
    assert_eq!(store.get(wp(51), a).unwrap().as_deref(), Some(&b"theirs"[..]));
}

#[test]
fn the_memory_store_keeps_the_store_contract() {
    keeps_the_store_contract(&MemoryStore::new());
}

#[test]
fn the_filesystem_store_keeps_the_store_contract() {
    let dir = tempfile::tempdir().unwrap();
    keeps_the_store_contract(&FsStore::open(dir.path()).unwrap());
}

#[test]
fn the_filesystem_store_keeps_stored_at_growing_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = FsStore::open(dir.path()).unwrap();
    assert_eq!(first.put(wp(50), ObjectName::Event(event(1)), b"a", NOW).unwrap(), Put::Created);
    drop(first);

    // The machine clock went back while the server was down.
    let reopened = FsStore::open(dir.path()).unwrap();
    assert_eq!(reopened.put(wp(50), ObjectName::Event(event(2)), b"b", NOW - 3_600_000).unwrap(), Put::Created);
    assert_eq!(stored_at(&reopened.index(wp(50), None, 10).unwrap()), [NOW, NOW + 1]);
}

#[test]
fn the_filesystem_store_removes_uncommitted_writes_and_lists_only_its_own_names() {
    let dir = tempfile::tempdir().unwrap();
    FsStore::open(dir.path()).unwrap().put(wp(50), ObjectName::Event(event(1)), b"a", NOW).unwrap();
    std::fs::write(dir.path().join("tmp/7"), b"half a write").unwrap();
    let folder = dir.path().join(format!("workpacks/{}/events", wp(50)));
    std::fs::write(folder.join("desktop.ini"), b"not ours").unwrap();

    let store = FsStore::open(dir.path()).unwrap();
    assert_eq!(std::fs::read_dir(dir.path().join("tmp")).unwrap().count(), 0);
    let names: Vec<_> = store.index(wp(50), None, 10).unwrap().iter().map(|entry| entry.name).collect();
    assert_eq!(names, [ObjectName::Event(event(1))]);
}

#[test]
fn racing_writers_of_one_name_cannot_overwrite_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(FsStore::open(dir.path()).unwrap());
    let name = ObjectName::SectionVersion(version(9));
    let start = Arc::new(Barrier::new(8));
    let writers: Vec<_> = (0..8u8)
        .map(|n| {
            let (store, start) = (Arc::clone(&store), Arc::clone(&start));
            std::thread::spawn(move || {
                // Writers 0 to 3 send the same bytes; 4 to 7 each send their own.
                let body = vec![if n < 4 { 0 } else { n }; 1024 * 1024];
                start.wait();
                (body.clone(), store.put(wp(50), name, &body, NOW).unwrap())
            })
        })
        .collect();
    let outcomes: Vec<_> = writers.into_iter().map(|writer| writer.join().unwrap()).collect();

    let created: Vec<_> = outcomes.iter().filter(|(_, outcome)| *outcome == Put::Created).collect();
    assert_eq!(created.len(), 1);
    let winner = &created[0].0;
    assert_eq!(store.get(wp(50), name).unwrap().as_ref(), Some(winner));
    for (body, outcome) in &outcomes {
        let expected = if body == winner { [Put::Created, Put::AlreadyStored] } else { [Put::Conflict; 2] };
        assert!(expected.contains(outcome), "{outcome:?}");
    }
    assert_eq!(std::fs::read_dir(dir.path().join("tmp")).unwrap().count(), 0, "no temporary file is left");
}

#[test]
fn fr_88_a_deletion_cut_short_after_its_marker_leaves_nothing_readable_and_the_next_start_finishes_it() {
    let dir = tempfile::tempdir().unwrap();
    let name = ObjectName::Event(event(1));
    let first = FsStore::open(dir.path()).unwrap();
    first.put(wp(50), name, b"a", NOW).unwrap();
    // The state a crash leaves between writing the marker and removing the folder.
    std::fs::write(dir.path().join(format!("deleted/{}", wp(50))), b"").unwrap();

    assert_eq!(first.get(wp(50), name).unwrap(), None);
    assert_eq!(first.index(wp(50), None, 10).unwrap(), []);
    assert_eq!(first.put(wp(50), ObjectName::Event(event(2)), b"b", NOW).unwrap(), Put::WorkpackDeleted);
    drop(first);

    let store = FsStore::open(dir.path()).unwrap();
    assert!(!dir.path().join(format!("workpacks/{}", wp(50))).exists(), "the next start removed the ciphertext");
    assert_eq!(store.put(wp(50), ObjectName::Event(event(2)), b"b", NOW).unwrap(), Put::WorkpackDeleted);
}

/// A backup tool can keep whole seconds only. The index still pages without a gap, also when a grant is taken out between
/// two pages, and a new object comes last.
#[test]
fn adr_0090_objects_that_a_restore_gave_one_time_are_still_listed_in_pages_without_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::open(dir.path()).unwrap();
    let names: BTreeSet<String> = (0..7)
        .map(|n| {
            let name = ObjectName::KeyGrant { epoch: 1, device_id: id(100 + n) };
            store.put(wp(50), name, b"x", NOW + n).unwrap();
            let file = File::options().write(true).open(dir.path().join(format!("workpacks/{}/{name}", wp(50))));
            file.unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(NOW / 1000)).unwrap();
            name.to_string()
        })
        .collect();
    drop(store);

    let restored = FsStore::open(dir.path()).unwrap();
    let mut listed = Vec::new();
    while let page = restored.index(wp(50), listed.last().map(|entry: &IndexEntry| entry.stored_at), 3).unwrap()
        && !page.is_empty()
    {
        if page.len() > 1 {
            restored.set_aside(wp(50), page[0].name, b"x").unwrap();
        }
        listed.extend(page);
    }
    assert_eq!(listed.len(), 7);
    assert_eq!(listed.iter().map(|entry| entry.name.to_string()).collect::<BTreeSet<_>>(), names);
    let last = listed[6].stored_at;
    restored.put(wp(50), ObjectName::Event(event(8)), b"new", last - 1_000).unwrap();
    assert_eq!(restored.index(wp(50), Some(last), 10).unwrap().len(), 1);
}
