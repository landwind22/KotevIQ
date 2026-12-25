//! Tender file intake reads the file in Rust, hashes the original bytes, and returns no path (FR-01, C-19).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;

use common::{Team, open_tender};
use kotev_desktop::ErrorCode;
use sha2::{Digest as _, Sha256};

#[test]
fn fr_01_file_intake_hashes_the_original_bytes_and_returns_no_path() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ITT.md");
    let bytes = b"\xef\xbb\xbf4.1 The contractor shall submit a valid ISO 14001 environmental certificate.\n";
    fs::write(&path, bytes).unwrap();

    let result = team.authority.app().ingest_tender_file_view(wp, &path, None).unwrap();
    assert!(result.requirements_added >= 1);
    assert_eq!(result.file_name, "ITT.md");

    let detail = team.authority.app().readiness_detail(wp).unwrap();
    let document = detail.documents.iter().find(|d| d.doc_id == result.doc_id).unwrap();
    let expected = hex::encode(Sha256::digest(bytes));
    assert_eq!(document.sha256.as_str(), expected);
    assert_eq!(document.file_name.as_str(), "ITT.md");

    let reply = serde_json::to_string(&result).unwrap();
    assert!(!reply.contains(path.to_str().unwrap()));
    assert!(!reply.contains(dir.path().to_str().unwrap()));
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn fr_01_an_unreadable_pdf_is_refused_and_the_source_file_is_unchanged() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ITT.pdf");
    let bytes = b"%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n";
    fs::write(&path, bytes).unwrap();
    let before = fs::metadata(&path).unwrap();

    let outcome = team.authority.app().ingest_tender_file_view(wp, &path, None);
    if team.authority.app().worker_client().is_none() {
        assert_eq!(outcome.unwrap_err().code, ErrorCode::Unavailable);
    } else {
        // A stub PDF is not a readable tender. The worker may refuse it, and the source stays.
        assert!(outcome.is_err());
    }

    let after = fs::metadata(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
}

#[test]
fn fr_80_app_open_discovers_the_python_worker_when_no_binary_is_installed() {
    let main = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../worker/main.py");
    assert!(main.is_file(), "worker/main.py is missing");
    let team = Team::enrolled();
    assert!(team.authority.app().worker_client().is_some(), "App::open did not start worker/main.py");
}

#[test]
fn fr_80_file_intake_parses_markdown_through_the_discovered_worker() {
    let team = Team::enrolled();
    assert!(team.authority.app().worker_client().is_some(), "App::open did not start worker/main.py");
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scope.md");
    fs::write(&path, "4.1 The contractor shall submit a valid ISO 14001 environmental certificate.\n").unwrap();
    let result = team.authority.app().ingest_tender_file_view(wp, &path, None).unwrap();
    assert!(result.requirements_added >= 1);
    assert_eq!(result.file_name, "scope.md");
}

#[test]
fn c_19_file_intake_refuses_a_missing_file_without_naming_its_path() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let missing = team.root.path().join("no-such-tender.md");
    let error = team.authority.app().ingest_tender_file_view(wp, &missing, None).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(!error.message.contains("no-such-tender"));
}
