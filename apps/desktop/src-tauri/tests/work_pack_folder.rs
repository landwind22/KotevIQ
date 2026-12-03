//! What the shared Work Pack folder holds, whatever someone with access to it deletes.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::{Team, answer, hse_section, open_tender};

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
