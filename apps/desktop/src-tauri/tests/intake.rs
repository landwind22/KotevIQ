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

/// The second page is not UTF-8. The app reads the others and says that one was left out.
#[test]
fn fr_80_a_page_that_cannot_be_read_is_counted_in_the_answer_and_on_the_document() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scope.txt");
    let mut bytes = b"4.1 The contractor shall submit a valid ISO 14001 environmental certificate.\x0c".to_vec();
    bytes.extend_from_slice(b"\xff\xfe\xff\x0c4.3 The contractor shall submit a method statement.");
    fs::write(&path, bytes).unwrap();

    let result = team.authority.app().ingest_tender_file_view(wp, &path, None).unwrap();
    assert_eq!(result.pages_unreadable, 1);
    let detail = team.authority.app().readiness_detail(wp).unwrap();
    let document = detail.documents.iter().find(|d| d.doc_id == result.doc_id).unwrap();
    assert_eq!((document.pages, document.readability.pages_unreadable), (Some(3), 1));
}

/// The whole way from a PDF to requirements. It needs a worker with Docling and its models:
/// `KOTEV_WORKER=<folder of the packaged worker>/kotev-worker cargo test -p kotev-desktop --test intake -- --ignored`
#[test]
#[ignore = "needs a packaged worker that reads PDFs, named by KOTEV_WORKER"]
fn fr_01_a_pdf_becomes_requirements_with_their_pages_and_clauses() {
    // `scripts/verify.sh` runs the ignored tests too, on PCs that have no such worker.
    if std::env::var_os("KOTEV_WORKER").is_none() {
        eprintln!("SKIPPED: KOTEV_WORKER names no worker that reads PDFs");
        return;
    }
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let pdf = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/itt.pdf");

    let result = team.authority.app().ingest_tender_file_view(wp, &pdf, None).unwrap();
    assert_eq!((result.requirements_added, result.pages_unreadable), (3, 0));
    let desk = team.authority.app().authority_desk(wp).unwrap();
    let found: Vec<_> = desk
        .requirements
        .iter()
        .filter(|r| r.doc_id == result.doc_id)
        .map(|r| (r.page.get(), r.clause_ref.as_deref().unwrap_or_default(), r.quote.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (1, "4.1", "The contractor shall hold a valid ISO 9001 certificate."),
            (1, "4.2", "The contractor shall submit a method statement for the works."),
            (2, "5.1", "The contractor shall submit a valid ISO 14001 environmental certificate."),
        ]
    );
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
