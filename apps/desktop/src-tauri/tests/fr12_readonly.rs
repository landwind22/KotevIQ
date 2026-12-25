//! FR-12: indexing never changes a source file's bytes or modification time.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::time::SystemTime;

use common::Team;
use kotev_store::FolderRuleKind;

#[test]
fn fr_12_indexing_leaves_source_bytes_and_mtime_unchanged() {
    let team = Team::enrolled();
    let folder = team.root.path().join("heritage");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("method-statement.md");
    let bytes = b"Approved method statement for confined space entry.\n";
    fs::write(&path, bytes).unwrap();
    let before = fs::metadata(&path).unwrap();
    let before_mtime = before.modified().unwrap_or(SystemTime::UNIX_EPOCH);

    let scopes = team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    let reply = serde_json::to_string(&scopes).unwrap();
    assert!(!reply.contains(folder.to_str().unwrap()));
    assert_eq!(scopes[0].display_name, "heritage");
    let summary = team.authority.app().index_heritage_folders().unwrap();
    assert!(summary.files_indexed >= 1);

    let after = fs::metadata(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap_or(SystemTime::UNIX_EPOCH), before_mtime);
    let _ = FolderRuleKind::Allow;

    fs::write(folder.join("later.md"), b"A later method statement.\n").unwrap();
    let again = team.authority.app().index_heritage_folders().unwrap();
    assert!(again.files_indexed >= 1, "a new file is picked up on the next pass");
    assert!(again.files_skipped_unchanged >= 1, "an unchanged file is not re-read as a new index");
}

#[test]
fn fr_12_indexing_a_pdf_leaves_source_bytes_unchanged() {
    let team = Team::enrolled();
    let folder = team.root.path().join("heritage-locked");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("Confidential_Pricing.pdf");
    fs::write(&path, b"%PDF-1.4 locked fixture\n").unwrap();
    team.authority.app().save_heritage_folder_view(folder.to_str().unwrap(), true).unwrap();
    let _ = team.authority.app().index_heritage_folders().unwrap();
    // Without a worker the PDF is skipped, and the source bytes stay as written.
    assert_eq!(fs::read(&path).unwrap(), b"%PDF-1.4 locked fixture\n");
}
