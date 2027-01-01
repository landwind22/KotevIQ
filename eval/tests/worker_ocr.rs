#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
#![allow(clippy::print_stderr, reason = "a skipped test says why on stderr")]

use std::path::Path;
use std::process::Command;

use kotev_app::ports::{
    DocumentParser, OcrProvenance, PageKind, ParsedDocument, ParsedPage, PortError, PortErrorKind, PortResult,
};
use kotev_domain::tender::{PageNo, ReadabilityReport, Sha256Hex};
use kotev_eval::golden::{Problem, Set, load_tender_with_parser};
use kotev_eval::score::MissReason;
use kotev_eval::{EvalConfig, evaluate_with_config};

fn eval_bin() -> &'static str {
    env!("CARGO_BIN_EXE_kotev-eval")
}

struct FakeOcrParser {
    pages: Vec<ParsedPage>,
    readability: ReadabilityReport,
}

impl DocumentParser for FakeOcrParser {
    fn preflight(&self, _path: &Path) -> PortResult<ReadabilityReport> {
        Ok(self.readability)
    }

    fn parse(&self, _path: &Path) -> PortResult<ParsedDocument> {
        Ok(ParsedDocument {
            sha256: Sha256Hex::parse(&"1".repeat(64)).map_err(|_| PortError::new(PortErrorKind::Invalid, "sha"))?,
            pages: self.pages.clone(),
            margins: String::new(),
            ocr_provenance: Some(OcrProvenance {
                engine: "rapidocr-onnxruntime".to_owned(),
                model_manifest_sha256: Some(
                    Sha256Hex::parse(&"a".repeat(64)).map_err(|_| PortError::new(PortErrorKind::Invalid, "sha"))?,
                ),
                languages: vec!["en".to_owned()],
                pages_ocr: 1,
                mean_confidence: Some(74),
                min_confidence: Some(74),
            }),
        })
    }
}

fn write_file_tender(root: &Path, doc_file: &str, golden_toml: &str) {
    let tender_dir = root.join("t01-ocr");
    std::fs::create_dir_all(&tender_dir).unwrap();
    std::fs::write(tender_dir.join(doc_file), "placeholder").unwrap();
    std::fs::write(tender_dir.join("golden.toml"), golden_toml).unwrap();
}

#[test]
fn fake_ocr_parser_scores_critical_field_accuracy_lookalike_catch_and_table_fidelity() {
    let dir = tempfile::tempdir().unwrap();
    let golden_toml = r#"
[tender]
synthetic = true
smoke = false
received_on = 2027-01-11
asked_on = 2027-02-15

[[document]]
id = "itt"
kind = "main"
file = "itt.pdf"

[[requirement]]
id = "R01"
document = "itt"
page = 1
clause = "4.1"
quote = "The Contractor shall maintain ISO 45001 and post USD 5,000 for API 5L-X65 piping."
mandatory = true
pass_fail = false
department = "hse"

[[evidence]]
requirement = "R01"
claim = "met"

[[question]]
id = "Q01"
ask = "Do we need ISO 45001?"
requirement = "R01"
expect = "met"

[[question]]
id = "Q02"
ask = "Do we need helicopter rescue coverage?"
expect = "not_found"

[[table_check]]
id = "T1"
document = "itt"
page = 1
cells = ["1", "Steel pipe, 12 inch", "340"]

[[table_check]]
id = "T2"
document = "itt"
page = 1
cells = ["2", "Gate valve", "18"]
"#;
    write_file_tender(dir.path(), "itt.pdf", golden_toml);
    let ocr_text = "\
4.1 The Contractor shall maintain IS0 45OO1 and post USD 5,OOO for API 5L-X65 piping.

| Item | Description | Quantity |
| --- | --- | --- |
| 1 | Steel pipe, 12 inch | 340 |
| 2 | Gate valve | 1B |
";
    let parser = FakeOcrParser {
        pages: vec![ParsedPage {
            number: PageNo::MIN,
            text: ocr_text.to_owned(),
            heading_path: vec!["4 Safety".to_owned()],
            ocr_used: true,
            ocr_confidence: Some(74),
            page_kind: PageKind::Scan,
            blocks: Vec::new(),
        }],
        readability: ReadabilityReport {
            pages_scanned: 1,
            pages_unreadable: 0,
            password_protected: false,
            ocr_confidence: Some(74),
        },
    };

    let report = evaluate_with_config(
        dir.path(),
        Set::Full,
        EvalConfig { parser: Some(&parser), use_embed_cache: true, ..EvalConfig::default() },
    )
    .unwrap();
    let tender = &report.tenders[0];
    assert!(
        tender.missed.iter().any(|m| m.requirement == "R01" && m.reason == MissReason::NotExtracted),
        "strict mandatory recall must not credit corrupted ISO 45001: {:?}",
        tender.missed
    );
    let ocr = report.overall_ocr.as_ref().expect("overall_ocr must be populated");
    assert_eq!((ocr.pages_total, ocr.pages_ocr, ocr.pages_unreadable), (1, 1, 0));
    assert_eq!(ocr.mean_ocr_confidence, Some(74.0));
    assert_eq!(ocr.min_ocr_confidence, Some(74));
    assert_eq!((ocr.critical_fields.part, ocr.critical_fields.whole), (1, 3));
    assert_eq!((ocr.lookalike_corrupted_caught.part, ocr.lookalike_corrupted_caught.whole), (2, 2));
    assert_eq!((ocr.table_rows.part, ocr.table_rows.whole), (1, 2));
    assert_eq!(tender.ocr.as_ref().unwrap().missed_table_checks, vec!["T2"]);
    assert_eq!(ocr.missed_table_checks, vec!["t01-ocr:T2"]);

    let json = serde_json::to_string(&report).unwrap();
    assert!(!json.contains("IS0 45OO1"), "report must never leak tender text");
    assert!(!json.contains("Steel pipe"), "report must never leak table cell text");
    assert!(!json.contains("itt.pdf"), "report must never leak file paths");
}

#[test]
fn file_backed_golden_rejects_path_traversal_missing_worker_and_ocr_pages_conflict() {
    let outside = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(outside.path(), "secret").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let base = |file: &str, extra: &str| {
        format!(
            r#"
[tender]
synthetic = true
smoke = false
received_on = 2027-01-11
asked_on = 2027-02-15

[[document]]
id = "itt"
kind = "main"
file = "{file}"
{extra}

[[requirement]]
id = "R01"
document = "itt"
page = 1
quote = "The Contractor shall hold ISO 9001."
mandatory = true
pass_fail = false
department = "qa_qc"

[[question]]
id = "Q01"
ask = "ISO 9001?"
requirement = "R01"
expect = "not_met"

[[question]]
id = "Q02"
ask = "Decoy?"
expect = "not_found"
"#
        )
    };
    let parser = FakeOcrParser {
        pages: vec![ParsedPage {
            number: PageNo::MIN,
            text: "The Contractor shall hold ISO 9001.".to_owned(),
            heading_path: Vec::new(),
            ocr_used: false,
            ocr_confidence: None,
            page_kind: PageKind::Native,
            blocks: Vec::new(),
        }],
        readability: ReadabilityReport::default(),
    };

    let escape_dir = dir.path().join("escape");
    std::fs::create_dir_all(&escape_dir).unwrap();
    std::fs::write(escape_dir.join("golden.toml"), base("../outside.txt", "")).unwrap();
    assert_eq!(load_tender_with_parser(&escape_dir, Some(&parser)).unwrap_err().problem, Problem::InvalidDocumentPath);

    let abs_dir = dir.path().join("abs");
    std::fs::create_dir_all(&abs_dir).unwrap();
    let abs_escaped = outside.path().to_str().unwrap().replace('\\', "\\\\");
    std::fs::write(abs_dir.join("golden.toml"), base(&abs_escaped, "")).unwrap();
    assert_eq!(load_tender_with_parser(&abs_dir, Some(&parser)).unwrap_err().problem, Problem::InvalidDocumentPath);

    #[cfg(unix)]
    {
        let sym_dir = dir.path().join("symlink");
        std::fs::create_dir_all(&sym_dir).unwrap();
        std::os::unix::fs::symlink(outside.path(), sym_dir.join("link.txt")).unwrap();
        std::fs::write(sym_dir.join("golden.toml"), base("link.txt", "")).unwrap();
        assert_eq!(load_tender_with_parser(&sym_dir, Some(&parser)).unwrap_err().problem, Problem::InvalidDocumentPath);
    }

    let conflict_dir = dir.path().join("conflict");
    std::fs::create_dir_all(&conflict_dir).unwrap();
    std::fs::write(conflict_dir.join("itt.txt"), "text").unwrap();
    std::fs::write(conflict_dir.join("golden.toml"), base("itt.txt", "ocr_pages = [1]")).unwrap();
    assert_eq!(load_tender_with_parser(&conflict_dir, Some(&parser)).unwrap_err().problem, Problem::OcrPagesWithFile);

    let missing_worker_dir = dir.path().join("noworker");
    std::fs::create_dir_all(&missing_worker_dir).unwrap();
    std::fs::write(missing_worker_dir.join("itt.txt"), "text").unwrap();
    std::fs::write(missing_worker_dir.join("golden.toml"), base("itt.txt", "")).unwrap();
    assert_eq!(load_tender_with_parser(&missing_worker_dir, None).unwrap_err().problem, Problem::WorkerRequired);

    let zero_page_dir = dir.path().join("empty_pages");
    std::fs::create_dir_all(&zero_page_dir).unwrap();
    std::fs::write(zero_page_dir.join("secret_tender.pdf"), "pdf").unwrap();
    std::fs::write(zero_page_dir.join("golden.toml"), base("secret_tender.pdf", "")).unwrap();
    let empty_parser = FakeOcrParser { pages: Vec::new(), readability: ReadabilityReport::default() };
    let empty_err = load_tender_with_parser(&zero_page_dir, Some(&empty_parser)).unwrap_err();
    assert_eq!(empty_err.problem, Problem::NoPages);
    assert!(!empty_err.to_string().contains("secret_tender.pdf"), "filename leaked in error: {empty_err}");
}

#[test]
fn cli_worker_flag_parses_markdown_tender_and_reports_table_and_timing() {
    let env_worker = std::env::var_os("KOTEV_WORKER").map(std::path::PathBuf::from).filter(|p| p.is_file());
    let worker_python = Path::new(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) {
        "../worker/.venv/Scripts/python.exe"
    } else {
        "../worker/.venv/bin/python"
    });
    if env_worker.is_none() && !worker_python.is_file() {
        eprintln!("SKIPPED: neither KOTEV_WORKER nor worker/.venv python is present");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let tender_dir = dir.path().join("t01-md");
    std::fs::create_dir_all(&tender_dir).unwrap();
    let markdown = "\
# 4 Quality and safety

4.1 The Contractor shall hold a valid ISO 45001 certificate.

| Item | Description | Qty |
| --- | --- | --- |
| 1 | Steel pipe | 340 |
";
    std::fs::write(tender_dir.join("itt.md"), markdown).unwrap();
    let golden_toml = r#"
[tender]
synthetic = true
smoke = false
received_on = 2027-01-11
asked_on = 2027-02-15

[[document]]
id = "itt"
kind = "main"
file = "itt.md"

[[requirement]]
id = "R01"
document = "itt"
page = 1
clause = "4.1"
quote = "The Contractor shall hold a valid ISO 45001 certificate."
mandatory = true
pass_fail = false
department = "hse"

[[question]]
id = "Q01"
ask = "Do we need an ISO 45001 certificate?"
requirement = "R01"
expect = "not_met"

[[question]]
id = "Q02"
ask = "Do we need maritime piracy insurance?"
expect = "not_found"

[[table_check]]
id = "T1"
document = "itt"
page = 1
cells = ["1", "Steel pipe", "340"]
"#;
    std::fs::write(tender_dir.join("golden.toml"), golden_toml).unwrap();
    let report_path = dir.path().join("report.json");
    let out = Command::new(eval_bin())
        .args([
            "--set",
            "full",
            "--golden",
            dir.path().to_str().unwrap(),
            "--worker",
            "--report",
            report_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("kotev-eval: worker docs=1 pages=1 ocr_pages=0 errors=0"), "{stdout}");
    assert!(stdout.contains("ocr: pages=0/1 unreadable=0"), "{stdout}");
    let report_json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(report_json["overall_ocr"]["table_rows"]["part"], 1);
    assert_eq!(report_json["overall_ocr"]["table_rows"]["whole"], 1);
}

#[test]
fn cli_refuses_invalid_worker_bin_and_zero_worker_timeout() {
    let bad_bin = Command::new(eval_bin())
        .args(["--set", "smoke", "--worker-bin", "/nonexistent/kotev-worker"])
        .output()
        .unwrap();
    assert_eq!(bad_bin.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&bad_bin.stderr));

    let bad_timeout = Command::new(eval_bin()).args(["--set", "smoke", "--worker-timeout-secs", "0"]).output().unwrap();
    assert_eq!(bad_timeout.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&bad_timeout.stderr));

    let both = Command::new(eval_bin())
        .args(["--set", "smoke", "--worker", "--worker-bin", "/nonexistent/kotev-worker"])
        .output()
        .unwrap();
    assert_eq!(both.status.code(), Some(2), "stderr: {}", String::from_utf8_lossy(&both.stderr));
}
