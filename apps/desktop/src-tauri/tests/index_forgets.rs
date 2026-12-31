//! FR-10: Heritage Search finds text only in files that the folder list allows now.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::{Pc, Team};
use kotev_app::ports::{ChunkIndex as _, DocumentParser, ParsedDocument, PortError, PortErrorKind, PortResult};
use kotev_desktop::indexer::{FilesWithoutText, RunLimits, forget_files_outside, index_selected_folders};
use kotev_domain::ids::Uuid7;
use kotev_domain::tender::ReadabilityReport;
use kotev_store::{FolderRuleKind, Store};
use kotev_testkit::fakes::{FakeDigest, SeqIds};
use kotev_testkit::fixtures::ts;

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

/// A run that waits for its turn goes by the list as it is then, not as it was when it began to wait.
#[test]
fn fr_10_a_clean_up_keeps_the_files_of_a_folder_that_was_allowed_while_it_waited() {
    let team = Team::enrolled();
    let bids = team.root.path().join("bids");
    fs::create_dir(&bids).unwrap();
    fs::write(bids.join("new.md"), "zanzibar rates").unwrap();
    let store = team.authority.store();
    let folder_list = Mutex::new(());
    std::thread::scope(|threads| {
        let turn = folder_list.lock().unwrap();
        let clean_up = threads.spawn(|| forget_files_outside(&store, &folder_list).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(200)); // It is waiting now.
        team.authority.app().save_heritage_folder_view(bids.to_str().unwrap(), true).unwrap();
        team.authority.app().index_heritage_folders().unwrap();
        drop(turn);
        assert_eq!(clean_up.join().unwrap().1, 0);
    });
    assert_eq!(found(&team.authority), ["new.md"]);
}

/// The person was asked about nothing, because the folder was searched. An exclusion that somebody saved in that moment
/// must not go with it.
#[test]
fn fr_10_a_removal_takes_only_the_rule_that_it_saw() {
    let team = Team::enrolled();
    let app = team.authority.app();
    let old = team.root.path().join("old");
    fs::create_dir(&old).unwrap();
    let scopes = app.save_heritage_folder_view(old.to_str().unwrap(), false).unwrap();
    let changed_meanwhile = |_: &str| {
        app.save_heritage_folder_view(old.to_str().unwrap(), true).unwrap();
        Ok(true)
    };
    let left = app.remove_heritage_folder_view(&scopes[0].scope_id, changed_meanwhile).unwrap();
    assert_eq!(left.len(), 1, "the new rule stays: {left:?}");
}

/// Somebody closed the folder above for a while. The rule still allows the one inside it, so nothing says that its files
/// are gone.
#[cfg(unix)]
#[test]
fn fr_10_a_folder_that_cannot_be_reached_keeps_its_text() {
    use std::os::unix::fs::PermissionsExt as _;
    let team = Team::enrolled();
    let app = team.authority.app();
    let bids = team.root.path().join("bids");
    let inside = bids.join("old").join("2026");
    fs::create_dir_all(&inside).unwrap();
    fs::write(inside.join("a.md"), "zanzibar rates").unwrap();
    app.save_heritage_folder_view(bids.to_str().unwrap(), true).unwrap();
    app.save_heritage_folder_view(bids.join("old").to_str().unwrap(), false).unwrap();
    app.save_heritage_folder_view(inside.to_str().unwrap(), true).unwrap();
    app.index_heritage_folders().unwrap();
    assert_eq!(found(&team.authority), ["a.md"]);

    let access = |mode| fs::set_permissions(bids.join("old"), fs::Permissions::from_mode(mode)).unwrap();
    access(0o000);
    let run = app.index_heritage_folders();
    access(0o755);
    run.unwrap();
    assert_eq!(found(&team.authority), ["a.md"]);
    fs::remove_dir_all(&inside).unwrap();
    app.index_heritage_folders().unwrap();
    assert_eq!(found(&team.authority), Vec::<String>::new(), "now the folder is known to be gone");
}

/// Finds no text in any file, and the first time the app locks while it reads.
struct LocksOnce<'a>(&'a Store, AtomicBool);

impl DocumentParser for LocksOnce<'_> {
    fn preflight(&self, _: &Path) -> PortResult<ReadabilityReport> {
        Err(PortError::new(PortErrorKind::Unavailable, "not asked"))
    }

    fn parse(&self, _: &Path) -> PortResult<ParsedDocument> {
        if !self.1.swap(true, Ordering::Relaxed) {
            self.0.seal_connection()?;
        }
        Err(PortError::new(PortErrorKind::Invalid, "damaged"))
    }
}

#[test]
fn fr_10_text_that_could_not_be_taken_out_while_the_app_was_locked_goes_with_the_next_run() {
    let root = tempfile::tempdir().unwrap();
    let bids = root.path().join("bids");
    fs::create_dir(&bids).unwrap();
    let file = bids.join("a.md");
    fs::write(&file, "zanzibar rates").unwrap();
    let store = Store::open(&root.path().join("kotev.db"), &[7; 32], Arc::new(FakeDigest)).unwrap();
    let now = ts("2027-02-01T08:00:00Z");
    let listed = fs::canonicalize(&bids).unwrap();
    store.save_heritage_folder(listed.to_str().unwrap(), FolderRuleKind::Allow, now).unwrap();
    let (ids, without_text) = (SeqIds::from(1), FilesWithoutText::default());
    let limits = RunLimits {
        stop: &|| false,
        without_text: &without_text,
        folder_list: &Mutex::default(),
        max_cpu_percent: None,
    };
    let run = |parser: Option<&dyn DocumentParser>| index_selected_folders(&store, parser, None, &ids, now, &limits);
    let hits = || store.keyword_search("zanzibar", 5).unwrap().len();
    run(None).unwrap();
    assert_eq!(hits(), 1);

    fs::write(&file, "a damaged file now").unwrap();
    let parser = LocksOnce(&store, AtomicBool::new(false));
    assert!(run(Some(&parser)).is_err(), "the app is locked");
    store.reopen_connection(&[7; 32]).unwrap();
    assert_eq!(hits(), 1);
    run(Some(&parser)).unwrap();
    assert_eq!(hits(), 0);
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
    let listed = fs::canonicalize(&bids).unwrap();
    team.authority.store().remove_heritage_folder(listed.to_str().unwrap(), FolderRuleKind::Allow).unwrap();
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
