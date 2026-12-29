//! FR-10: Heritage Search finds text only in files that the folder list allows now.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::sync::atomic::AtomicBool;

use common::{Pc, Team};
use kotev_app::ports::ChunkIndex as _;
use kotev_domain::ids::Uuid7;

fn found(pc: &Pc) -> Vec<String> {
    let store = pc.store();
    let rows: Vec<i64> = store.keyword_search("zanzibar", 20).unwrap().iter().map(|hit| hit.chunk_rowid).collect();
    let mut names: Vec<String> = store.load_chunks(&rows).unwrap().into_values().map(|c| c.file_name).collect();
    names.sort();
    names
}

#[test]
fn fr_10_a_folder_that_leaves_the_list_takes_its_files_out_of_the_search_at_once() {
    let team = Team::enrolled();
    let app = team.authority.app();
    let bids = team.root.path().join("bids");
    let old = bids.join("old");
    fs::create_dir_all(&old).unwrap();
    fs::write(bids.join("new.md"), "zanzibar rates").unwrap();
    fs::write(old.join("old.md"), "zanzibar rates").unwrap();
    let id_of = |scopes: &[kotev_desktop::operations::HeritageScopeView], name: &str| {
        scopes.iter().find(|scope| scope.display_name == name).unwrap().scope_id.clone()
    };

    app.save_heritage_folder_view(old.to_str().unwrap(), true).unwrap();
    app.index_heritage_folders().unwrap();
    app.save_heritage_folder_view(bids.to_str().unwrap(), true).unwrap();
    app.index_heritage_folders().unwrap();
    assert_eq!(found(&team.authority), ["new.md", "old.md"]);

    let scopes = app.save_heritage_folder_view(old.to_str().unwrap(), false).unwrap();
    assert_eq!(found(&team.authority), ["new.md"], "a folder that is left out leaves the search without another run");

    let scopes = app.remove_heritage_folder_view(&id_of(&scopes, "old"), |_| Ok(false)).unwrap();
    assert_eq!(scopes.len(), 2, "the person said no, so the folder is still left out");
    app.index_heritage_folders().unwrap();
    assert_eq!(found(&team.authority), ["new.md"]);

    let asked_about = |path: &str| Ok(path == fs::canonicalize(&old).unwrap().to_str().unwrap());
    let scopes = app.remove_heritage_folder_view(&id_of(&scopes, "old"), asked_about).unwrap();
    assert_eq!(scopes.len(), 1);
    app.index_heritage_folders().unwrap();
    assert_eq!(found(&team.authority), ["new.md", "old.md"], "the folder above it still allows its files");

    let gone = id_of(&scopes, "bids");
    let not_asked = |_: &str| -> Result<bool, _> { panic!("less is searched, so nobody is asked") };
    assert_eq!(app.remove_heritage_folder_view(&gone, not_asked).unwrap(), []);
    assert_eq!(found(&team.authority), Vec::<String>::new());
    assert!(bids.join("new.md").exists(), "the files themselves stay");
    assert!(app.remove_heritage_folder_view(&gone, not_asked).is_err(), "a folder that is not on the list");
    assert!(app.remove_heritage_folder_view(&Uuid7::from_parts(1, &[0; 10]).to_string(), not_asked).is_err());
}

#[test]
fn fr_10_the_next_run_finishes_a_removal_that_was_cut_short() {
    let team = Team::enrolled();
    let app = team.authority.app();
    let bids = team.root.path().join("bids");
    fs::create_dir(&bids).unwrap();
    fs::write(bids.join("new.md"), "zanzibar rates").unwrap();
    app.save_heritage_folder_view(bids.to_str().unwrap(), true).unwrap();
    app.index_heritage_folders().unwrap();
    assert_eq!(found(&team.authority), ["new.md"]);

    // The app stopped after the rule left and before the files did.
    team.authority.store().remove_heritage_folder(fs::canonicalize(&bids).unwrap().to_str().unwrap()).unwrap();
    app.index_heritage_folders_while_idle(&AtomicBool::new(false)).unwrap();
    assert_eq!(found(&team.authority), Vec::<String>::new());
}

#[test]
fn e_08_a_file_that_is_deleted_leaves_the_search_when_the_watcher_reports_it() {
    let team = Team::enrolled();
    let app = team.authority.app();
    let bids = team.root.path().join("bids");
    fs::create_dir(&bids).unwrap();
    let file = fs::canonicalize(&bids).unwrap().join("new.md");
    fs::write(&file, "zanzibar rates").unwrap();
    app.save_heritage_folder_view(bids.to_str().unwrap(), true).unwrap();
    app.index_heritage_folders().unwrap();
    fs::remove_file(&file).unwrap();
    app.index_changed_heritage_file(&file).unwrap();
    assert_eq!(found(&team.authority), Vec::<String>::new());
}
