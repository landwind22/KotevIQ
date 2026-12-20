#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
#![allow(clippy::print_stderr, reason = "a skipped test says why on stderr")]
//! The client against the real Python worker in `worker/`, started through its uv environment.
//! Skipped, with a message, when `uv` is not installed.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use kotev_app::ports::{DocumentParser, PortErrorKind};
use kotev_worker_client::{DocxInsertion, DocxParagraph, DocxRun, WorkerClient, WorkerCommand};

fn worker_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../worker")
}

/// The worker's Python interpreter. The client runs it directly, not through `uv run`, so that a
/// kill reaches the worker itself.
fn worker_python() -> Option<&'static PathBuf> {
    static PYTHON: OnceLock<Option<PathBuf>> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            let output = Command::new("uv")
                .args(["run", "--offline", "--directory"])
                .arg(worker_dir())
                .args(["python", "-c", "import sys; print(sys.executable)"])
                .output();
            match output {
                Ok(out) if out.status.success() => Some(PathBuf::from(String::from_utf8(out.stdout).ok()?.trim())),
                _ => {
                    eprintln!("SKIPPED: uv is not installed or the worker environment is not synced");
                    None
                }
            }
        })
        .as_ref()
}

fn real_worker() -> Option<WorkerClient> {
    let command =
        WorkerCommand { program: worker_python()?.clone(), args: vec![worker_dir().join("main.py").into_os_string()] };
    Some(WorkerClient::new(command, Duration::from_secs(30)))
}

#[test]
fn fr_80_preflight_and_parse_a_markdown_pack_through_the_real_worker() {
    let Some(client) = real_worker() else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("itt.md");
    std::fs::write(&file, "# 4 Scope\n## 4.2 Works\nSupply the pumps.\u{c}Install them.\u{c}# 5 Pricing\nRates")
        .unwrap();

    let report = client.preflight(&file).unwrap();
    assert_eq!((report.pages_scanned, report.pages_unreadable, report.password_protected), (0, 0, false));

    let document = client.parse(&file).unwrap();
    let pages: Vec<(u32, &str, Vec<&str>)> = document
        .pages
        .iter()
        .map(|page| (page.number.get(), page.text.as_str(), page.heading_path.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(
        pages,
        [
            (1, "# 4 Scope\n## 4.2 Works\nSupply the pumps.", vec!["4 Scope", "4.2 Works"]),
            (2, "Install them.", vec!["4 Scope", "4.2 Works"]),
            (3, "# 5 Pricing\nRates", vec!["5 Pricing"]),
        ]
    );
    assert_eq!(document.sha256.as_str().len(), 64);
}

#[test]
fn fr_80_a_password_protected_file_is_reported_by_preflight_and_denied_by_parse() {
    let Some(client) = real_worker() else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("locked.docx");
    let mut ole = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
    ole.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&file, ole).unwrap();
    assert!(client.preflight(&file).unwrap().password_protected);
    assert_eq!(client.parse(&file).unwrap_err().kind, PortErrorKind::Denied);
}

#[test]
fn refusals_from_the_real_worker_keep_their_kind_and_the_worker_keeps_serving() {
    let Some(client) = real_worker() else { return };
    let dir = tempfile::tempdir().unwrap();
    let drawing = dir.path().join("plan.dwg");
    std::fs::write(&drawing, b"AC1032").unwrap();
    let binary = dir.path().join("binary.txt");
    std::fs::write(&binary, b"\xff\xfe\x00").unwrap();
    assert_eq!(client.parse(&dir.path().join("gone.txt")).unwrap_err().kind, PortErrorKind::NotFound);
    assert_eq!(client.parse(&drawing).unwrap_err().kind, PortErrorKind::Invalid);
    assert_eq!(client.parse(&binary).unwrap_err().kind, PortErrorKind::Invalid);
    assert_eq!(client.preflight(&binary).unwrap().pages_unreadable, 1);
    let text = dir.path().join("ok.txt");
    std::fs::write(&text, "still serving").unwrap();
    assert_eq!(client.parse(&text).unwrap().pages[0].text, "still serving");
}

#[test]
fn fr_36_and_c_13_build_docx_and_redact_pii_run_through_the_real_worker() {
    let Some(client) = real_worker() else { return };
    let docx = client
        .build_docx(&[DocxParagraph {
            runs: vec![
                DocxRun { text: "Base text. ".into(), inserted: None },
                DocxRun {
                    text: "Verified insertion.".into(),
                    inserted: Some(DocxInsertion { author: "Authority".into(), at: "2027-02-26T10:00:00Z".into() }),
                },
            ],
        }])
        .unwrap();
    assert!(docx.bytes.starts_with(b"PK\x03\x04"));
    assert_eq!(docx.sha256.as_str().len(), 64);

    let redacted = client.redact_pii("Email qa@epc.example or call +234 800 123 4567.").unwrap();
    assert_eq!(redacted.redactions, 2);
    assert!(redacted.text.contains("[EMAIL]"));
    assert!(redacted.text.contains("[PHONE]"));
}
