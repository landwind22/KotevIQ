//! What the shared Work Pack folder holds, whatever someone with access to it deletes.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use common::{Team, answer, hse_section, open_tender, tender};
use kotev_app::ports::ObjectName;
use kotev_desktop::SyncReport;
use kotev_domain::event::{SectionSeed, TenderCreated};
use kotev_domain::ids::{EventId, WorkpackId};
use kotev_domain::org::Department;
use kotev_testkit::fixtures::{id, text};

/// Every file under `dir`, at any depth, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

/// Whoever can delete from the folder can only delay the team: the next sync of any PC that
/// holds an event or a section file puts back the very bytes, even of events it did not write.
#[test]
fn f8_an_overwritten_event_file_is_set_aside_by_the_pc_that_fetches_it_and_put_back_by_its_holder() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    team.sync_all();
    let folder = team.workpack_dir.join(workpack_id.to_string());
    let before = files(&folder);
    answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 1", &[]);
    team.hse_lead.app().sync().unwrap();
    let written = files(&folder);
    let event = written
        .keys()
        .find(|path| path.starts_with(folder.join("events")) && !before.contains_key(*path))
        .unwrap()
        .clone();
    std::fs::write(&event, b"not an event").unwrap();

    // The Finance lead fetches the damaged file and sets it aside; the HSE lead, who wrote it, puts it back.
    team.finance_lead.app().sync().unwrap();
    team.hse_lead.app().sync().unwrap();
    team.finance_lead.app().sync().unwrap();
    let (set_aside, listed): (BTreeMap<_, _>, BTreeMap<_, _>) = files(&folder)
        .into_iter()
        .partition(|(path, _)| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(".set-aside.")));
    assert_eq!(listed, written, "the same names with the same bytes");
    assert_eq!(
        set_aside.into_values().collect::<Vec<_>>(),
        [b"not an event".to_vec()],
        "the damaged bytes are kept aside"
    );
}

#[test]
fn a_sync_pulls_a_folder_without_a_tender_again_only_once_its_listing_changes() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    let junk: BTreeSet<WorkpackId> = (0..200u8).map(|n| WorkpackId::from_bytes([n; 32])).collect();
    for id in &junk {
        std::fs::create_dir(team.workpack_dir.join(id.to_string())).unwrap();
    }
    let pulled_junk = |report: &SyncReport| junk.iter().filter(|id| report.pulled.contains_key(id)).count();
    let bm = team.bid_manager.app();

    assert_eq!(pulled_junk(&bm.sync().unwrap()), 200, "each folder is pulled once");
    let again = bm.sync().unwrap();
    assert_eq!(pulled_junk(&again), 0, "and not again while it stays as it was");
    assert!(again.pulled.contains_key(&workpack_id), "the tender is pulled on every sync");

    let changed = *junk.first().unwrap();
    let name = ObjectName::event(EventId::from_bytes([7; 32]));
    let path = team.workpack_dir.join(changed.to_string()).join(name.as_str());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"not an event").unwrap();
    let after_change = bm.sync().unwrap();
    assert_eq!(pulled_junk(&after_change), 1, "only the folder whose listing changed");
    assert!(after_change.pulled.contains_key(&changed));
}

fn a_second_tender(team: &Team) -> (WorkpackId, PathBuf) {
    let created = TenderCreated {
        title: text("Water Treatment Works"),
        sections: vec![
            SectionSeed { section_id: id(40), department: Department::Hse, owner_key_id: id(3) },
            SectionSeed { section_id: id(41), department: Department::Finance, owner_key_id: id(4) },
        ],
        ..tender(team.authority.app().device_id())
    };
    let workpack_id = team.bid_manager.app().open_work_pack(created).unwrap();
    team.bid_manager.app().sync().unwrap();
    let events = team.workpack_dir.join(workpack_id.to_string()).join("events");
    let mut created = std::fs::read_dir(events).unwrap().map(|entry| entry.unwrap().path());
    let creation = created.next().unwrap();
    assert!(created.next().is_none(), "the creation event alone");
    (workpack_id, creation)
}

#[cfg(unix)]
#[test]
fn a_folder_whose_creation_event_could_not_be_read_is_pulled_again_and_its_tender_appears() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt as _;

    use kotev_app::ports::PortErrorKind;

    let team = Team::enrolled();
    open_tender(&team);
    let (workpack_id, creation) = a_second_tender(&team);
    let hse = team.hse_lead.app();
    std::fs::set_permissions(&creation, Permissions::from_mode(0o000)).unwrap();
    // File modes do not bind root, as in the gate's run inside a user namespace; the run outside
    // it covers this test.
    if std::fs::read(&creation).is_ok() {
        return;
    }
    let blocked = hse.sync().unwrap();
    let waiting = &blocked.pulled[&workpack_id].waiting;
    assert!(waiting.iter().any(|(_, error)| error.kind == PortErrorKind::Unavailable), "{waiting:?}");
    assert!(!hse.workpacks().unwrap().contains(&workpack_id), "control: no tender while it cannot be read");

    std::fs::set_permissions(&creation, Permissions::from_mode(0o644)).unwrap();
    hse.sync().unwrap();
    assert!(hse.workpacks().unwrap().contains(&workpack_id), "the tender appears once it can be read");
}

/// The holder puts the event back under the same name (ADR-0042), so a listing of names alone
/// would miss it.
#[test]
fn a_folder_whose_damaged_creation_event_is_put_back_whole_yields_its_tender_on_the_next_sync() {
    let team = Team::enrolled();
    open_tender(&team);
    let (workpack_id, creation) = a_second_tender(&team);
    let hse = team.hse_lead.app();
    std::fs::write(&creation, b"not an event").unwrap();
    hse.sync().unwrap();
    assert!(!hse.workpacks().unwrap().contains(&workpack_id), "control: no tender from the damaged file");

    team.bid_manager.app().sync().unwrap();
    assert!(std::fs::read(&creation).unwrap() != b"not an event", "control: the holder put the event back");
    hse.sync().unwrap();
    assert!(hse.workpacks().unwrap().contains(&workpack_id), "the tender appears once its event is whole");
}

#[test]
fn an_object_deleted_from_the_folder_comes_back_at_the_next_sync_of_any_pc_that_holds_it() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    answer(&team.hse_lead, workpack_id, hse_section(), "HSE plan, version 1", &[]);
    team.sync_all();
    let folder = team.workpack_dir.join(workpack_id.to_string());
    let before = files(&folder);
    let deleted: Vec<&PathBuf> = before
        .keys()
        .filter(|path| path.starts_with(folder.join("events")) || path.starts_with(folder.join("objects")))
        .collect();
    assert!(deleted.len() >= 5, "the tender's events and the section file: {deleted:?}");
    for path in &deleted {
        std::fs::remove_file(path).unwrap();
    }

    // The Finance lead wrote none of them, and its next sync puts every one back.
    let report = team.finance_lead.app().sync().unwrap();
    assert_eq!(report.pulled[&workpack_id].put_back.len(), deleted.len(), "{report:?}");
    assert_eq!(files(&folder), before, "the same names with the same bytes");
    team.sync_all();

    // A section file alone, whose event is still there, comes back too.
    let section_file = deleted.iter().find(|path| path.starts_with(folder.join("objects"))).unwrap();
    std::fs::remove_file(section_file).unwrap();
    team.bid_manager.app().sync().unwrap();
    assert_eq!(files(&folder), before);
}
