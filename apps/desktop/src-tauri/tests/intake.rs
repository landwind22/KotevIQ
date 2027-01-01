//! Tender file intake reads the file in Rust, hashes the original bytes, and returns no path (FR-01, C-19).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use common::{Team, open_tender};
use kotev_app::ports::{
    GenerationRequest, ParsedDocument, ParsedPage, PortError, PortErrorKind, PortResult, TextGenerator,
};
use kotev_desktop::ErrorCode;
use kotev_domain::tender::{DocKind, NonEmptyText, PageNo, ReadabilityReport, Sha256Hex};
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
        assert_eq!(outcome.unwrap_err().code, ErrorCode::FileTypeNotRead);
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

#[test]
fn fr_107_the_words_of_a_page_are_shown_on_the_pc_that_read_it() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scope.md");
    let printed = "The site is on Bonny Island.\n4.1 The contractor shall submit a valid ISO 14001 certificate.\n";
    fs::write(&path, printed).unwrap();
    let app = team.authority.app();
    let doc_id = app.ingest_tender_file_view(wp, &path, None).unwrap().doc_id;
    let page = PageNo::new(1).unwrap();
    // What the AI passed over is what somebody who doubts it has to read.
    let here = app.source_page(doc_id, page).unwrap();
    assert!(here.page_text.unwrap().contains("Bonny Island"));
    assert!(here.clauses.iter().all(|clause| !clause.quote.as_str().contains("Bonny Island")));
    team.sync_all();
    let there = team.bid_manager.app().source_page(doc_id, page).unwrap();
    assert_eq!((there.page_text, there.clauses.len()), (None, here.clauses.len()), "only one PC holds the text");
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
fn fr_01_the_same_file_is_added_once_and_the_refusal_says_so() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    // No reader takes the name of the copy, so its refusal shows that nobody tried to read it.
    let [first, copy] = ["ITT.md", "ITT.xyz"].map(|name| dir.path().join(name));
    fs::write(&first, "4.1 The contractor shall submit a valid ISO 14001 environmental certificate.\n").unwrap();
    fs::copy(&first, &copy).unwrap();
    let app = team.authority.app();
    app.ingest_tender_file_view(wp, &first, None).unwrap();
    for again in [&first, &copy] {
        assert_eq!(app.ingest_tender_file_view(wp, again, None).unwrap_err().code, ErrorCode::AlreadyAdded);
    }
    let text = fs::read_to_string(&first).unwrap();
    assert_eq!(app.ingest_document_text_view(wp, "ITT.md", None, &text).unwrap_err().code, ErrorCode::AlreadyAdded);
}

/// Without this an addendum chosen before the main document would become a main document itself.
#[test]
fn fr_06_an_addendum_needs_the_main_document_that_it_changes() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let [main, addendum] = ["ITT.md", "Addendum 1.md"].map(|name| dir.path().join(name));
    fs::write(&main, "4.1 The contractor shall submit a valid ISO 14001 environmental certificate.\n").unwrap();
    fs::write(&addendum, "9.1 The contractor shall submit a method statement.\n").unwrap();
    let app = team.authority.app();
    let read = |path, amends| app.ingest_tender_file_view(wp, path, amends);
    let nothing = "01a0c450-6c0b-700b-8000-000000000099".parse().unwrap();
    assert_eq!(read(&addendum, Some(nothing)).unwrap_err().code, ErrorCode::NotFound);

    let itt = read(&main, None).unwrap().doc_id;
    let first = read(&addendum, Some(itt)).unwrap().doc_id;
    let kinds: Vec<_> = app.readiness_detail(wp).unwrap().documents.iter().map(|d| (d.doc_id, d.kind)).collect();
    assert!(kinds.contains(&(first, DocKind::Addendum { addendum_no: 1 })), "{kinds:?}");
    fs::write(&addendum, "9.2 The contractor shall submit a work plan.\n").unwrap();
    assert_eq!(read(&addendum, Some(first)).unwrap_err().code, ErrorCode::NotFound, "an addendum is no main document");
}

/// The interface reads `denied` as "KotevIQ is locked" and leaves the screen, so a file must never answer it.
#[test]
fn fr_01_a_file_that_does_not_open_is_not_reported_as_a_locked_app() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let locked = dir.path().join("Locked.docx");
    // The first bytes of the container that Office uses for a file with a password.
    let mut bytes = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
    bytes.resize(512, 0);
    bytes.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    fs::write(&locked, bytes).unwrap();
    let app = team.authority.app();
    assert!(app.worker_client().is_some(), "App::open did not start worker/main.py");
    assert_eq!(app.ingest_tender_file_view(wp, &locked, None).unwrap_err().code, ErrorCode::FileNotOpened);
    let old_word = dir.path().join("Old.doc");
    fs::write(&old_word, "a file of a type that no reader takes").unwrap();
    assert_eq!(app.ingest_tender_file_view(wp, &old_word, None).unwrap_err().code, ErrorCode::FileTypeNotRead);
    // A folder opens as a file on no system.
    let folder = dir.path().join("Folder.md");
    fs::create_dir(&folder).unwrap();
    assert_eq!(app.ingest_tender_file_view(wp, &folder, None).unwrap_err().code, ErrorCode::FileNotOpened);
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

/// A model that takes so long that something else happens before it answers.
struct SlowModel<F>(F);

impl<F: Fn() + Send + Sync> TextGenerator for SlowModel<F> {
    fn generate_json(&self, _: &GenerationRequest) -> PortResult<String> {
        (self.0)();
        Err(PortError::new(PortErrorKind::Unavailable, "no answer"))
    }
}

fn one_page(text: &str) -> ParsedDocument {
    let page = ParsedPage {
        number: std::num::NonZeroU32::MIN,
        text: text.to_owned(),
        heading_path: Vec::new(),
        ocr_used: false,
        ocr_confidence: None,
        page_kind: kotev_app::ports::PageKind::Native,
        blocks: Vec::new(),
    };
    let sha256 = Sha256Hex::parse(&hex::encode(Sha256::digest(text))).unwrap();
    ParsedDocument { sha256, pages: vec![page], margins: String::new(), ocr_provenance: None }
}

#[test]
fn fr_74_a_file_whose_reading_outlives_the_lock_is_not_added_by_halves() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let app = team.authority.app();
    app.configure_app_lock("kotev-pilot-2026", 15).unwrap();
    let names = || -> Vec<String> {
        app.readiness_detail(wp).unwrap().documents.iter().map(|d| d.file_name.to_string()).collect()
    };
    let before = names();
    let parsed = one_page("4.1 The contractor shall submit a valid ISO 14001 environmental certificate.\n");
    let read = |model: Option<&dyn TextGenerator>| {
        let name = NonEmptyText::new("ITT.md").unwrap();
        app.ingest_tender_document(wp, name, DocKind::Main, &parsed, ReadabilityReport::default(), model)
    };
    let locks = SlowModel(|| assert!(app.lock_app_now().unwrap().locked));
    assert!(read(Some(&locks)).is_err(), "the app is locked");
    assert!(app.unlock_app("kotev-pilot-2026").unwrap());
    assert_eq!(names(), before, "no document without its requirements");

    // The idle limit passes and nobody asks for the status, so nothing has closed the store yet.
    let idle = SlowModel(|| team.set_clocks("2027-02-01T12:00:00Z"));
    assert!(read(Some(&idle)).is_err(), "the app is locked");
    assert!(app.unlock_app("kotev-pilot-2026").unwrap());
    assert_eq!(names(), before, "a file that was read after the limit is not added");
    let (_, added, _) = read(None).unwrap();
    assert_eq!(added, 1, "and the user can choose the file again");
}

/// The colleague's PC replaces a clause that this PC still holds as it was. An addendum compared with the old clause
/// would be refused after its document was added, and nobody could add it again.
#[test]
fn fr_06_an_addendum_is_compared_with_what_a_colleague_changed_meanwhile() {
    let mut team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, text: &str| {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        path
    };
    let clause = |days: u32| format!("7.1 The contractor shall submit the method statement within {days} days.\n");
    let amended = |days: u32| format!("Clause 7.1 is amended to read as follows:\n{}", clause(days));
    let main = team.authority.app().ingest_tender_file_view(wp, &file("ITT.md", &clause(10)), None).unwrap().doc_id;
    team.sync_all();
    let colleague = |name: &str, days| {
        let app = team.bid_manager.app();
        assert_eq!(
            app.ingest_tender_file_view(wp, &file(name, &amended(days)), Some(main)).unwrap().superseded_count,
            1
        );
        app.sync().unwrap();
    };

    colleague("Addendum 1.md", 20);
    let was_asked = AtomicBool::new(false);
    let late = SlowModel(|| {
        team.authority.app().sync().unwrap();
        was_asked.store(true, Ordering::Relaxed);
    });
    let name = NonEmptyText::new("Addendum 2.md").unwrap();
    let kind = DocKind::Addendum { addendum_no: 2 };
    let app = team.authority.app();
    let read =
        app.ingest_tender_document(wp, name, kind, &one_page(&amended(30)), ReadabilityReport::default(), Some(&late));
    assert!(was_asked.load(Ordering::Relaxed));
    assert_eq!(read.unwrap().2, 1, "the sync came while the model was at work");
    team.sync_all();

    colleague("Addendum 3.md", 40);
    team.authority.restart();
    let path = file("Addendum 4.md", &amended(50));
    let read = team.authority.app().ingest_tender_file_view(wp, &path, Some(main)).unwrap();
    assert_eq!(read.superseded_count, 1, "the first command after a start reads the Work Pack first");
}
