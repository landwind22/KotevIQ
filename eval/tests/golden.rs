#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The golden parser: a valid file reads into typed values, and every malformed file is an error
//! that names its line. Nothing is skipped silently.

use std::collections::BTreeMap;

use kotev_domain::org::Department;
use kotev_eval::golden::{
    Expect, ExpectedStatus, GoldenDocKind, GoldenError, GoldenTender, Location, Problem, Set, load_set, load_tender,
    on_page, parse,
};
use kotev_sectionalizer::AddendumScope;

const PAGE_1: &str = "\
INVITATION TO TENDER                                   Page 1 of 2

4.1 The Contractor shall submit a valid ISO 45001 certi-
fication for its management system.

4.2 Tenderers should describe their training programme.";

const PAGE_2: &str = "4.3 Bids without a bid bond will be rejected.";

const ADDENDUM: &str = "Clause 4.2 is deleted.";

const VALID: &str = r#"[tender]
synthetic = true
smoke = true
received_on = 2027-01-11
asked_on = 2027-02-15

[[document]]
id = "itt"
kind = "main"
ocr_pages = [2]

[[document]]
id = "add-1"
kind = "addendum"
amends = "itt"
scope = "partial"

[[requirement]]
id = "R1"
document = "itt"
page = 1
clause = "4.1"
quote = "The Contractor shall submit a valid ISO 45001 certification for its management system."
mandatory = true
pass_fail = false
department = "hse"

[[requirement]]
id = "R2"
document = "itt"
page = 2
quote = "Bids without a bid bond will be rejected."
mandatory = true
pass_fail = true
department = "finance"

[[evidence]]
requirement = "R1"
claim = "met"
expires_on = 2027-02-01

[[evidence]]
requirement = "R2"
claim = "met"

[[question]]
id = "Q1"
ask = "Is an ISO 45001 certificate needed?"
requirement = "R1"
expect = "not_met"

[[question]]
id = "Q2"
ask = "Do we need a bid bond?"
requirement = "R2"
expect = "met"

[[question]]
id = "D1"
ask = "Is a parent company guarantee required?"
expect = "not_found"
"#;

fn pages() -> BTreeMap<String, Vec<String>> {
    BTreeMap::from([
        (String::from("itt"), vec![PAGE_1.to_owned(), PAGE_2.to_owned()]),
        (String::from("add-1"), vec![ADDENDUM.to_owned()]),
    ])
}

fn parsed(source: &str) -> Result<GoldenTender, GoldenError> {
    let pages = pages();
    parse("t01", source, &|id: &str| pages.get(id).cloned().ok_or_else(|| (String::from("folder"), Problem::NoPages)))
}

/// The 1-based line of the first line of `source` that contains `needle`.
fn line(source: &str, needle: &str) -> usize {
    source.lines().position(|l| l.contains(needle)).expect("the needle is in the source") + 1
}

fn fails(source: &str) -> (usize, Problem) {
    let error = parsed(source).expect_err("the golden file is malformed");
    assert_eq!(error.tender, "t01");
    let Location::Line(line) = error.at else { unreachable!("a golden.toml problem names a line, not {:?}", error.at) };
    (line, error.problem)
}

#[test]
fn golden_a_valid_file_reads_into_typed_values() {
    let golden = parsed(VALID).unwrap();
    assert_eq!(golden.documents.len(), 2);
    assert_eq!(golden.documents[1].kind, GoldenDocKind::Addendum { amends: 0, scope: AddendumScope::Partial });
    assert!(!golden.documents[0].pages[0].ocr_used && golden.documents[0].pages[1].ocr_used);
    assert_eq!(golden.requirements[1].department, Department::Finance);
    assert!(golden.requirements[1].pass_fail);
    let expects: Vec<Expect> = golden.questions.iter().map(|q| q.expect).collect();
    assert_eq!(
        expects,
        [
            Expect::Found { requirement: 0, status: ExpectedStatus::NotMet },
            Expect::Found { requirement: 1, status: ExpectedStatus::Met },
            Expect::NotFound,
        ]
    );
}

#[test]
fn golden_a_quote_tolerates_whitespace_and_a_line_end_hyphen_only() {
    assert!(on_page("valid ISO 45001 certification for", PAGE_1));
    assert!(on_page("valid ISO 45001 certi-fication for", PAGE_1));
    assert!(on_page("Tenderers   should\ndescribe", PAGE_1));
    assert!(!on_page("valid ISO 45001 certificate", PAGE_1), "a changed word");
    assert!(!on_page("tenderers should describe", PAGE_1), "a changed case");
    assert!(!on_page("   ", PAGE_1));
}

#[test]
fn golden_an_unknown_key_names_its_line() {
    let source = VALID.replace("clause = \"4.1\"", "clause = \"4.1\"\nweight = 2");
    let (at, problem) = fails(&source);
    assert_eq!(at, line(&source, "weight = 2"));
    assert!(matches!(problem, Problem::Syntax(ref m) if m.contains("weight")), "{problem:?}");
}

#[test]
fn golden_a_missing_key_names_its_table() {
    let source = VALID.replace("department = \"finance\"\n", "");
    let (at, problem) = fails(&source);
    assert!(matches!(problem, Problem::Syntax(ref m) if m.contains("department")), "{problem:?}");
    assert!((line(&source, "id = \"R2\"") - 1..=line(&source, "pass_fail = true")).contains(&at), "line {at}");
}

#[test]
fn golden_a_wrong_value_names_its_line() {
    let source = VALID.replace("department = \"finance\"", "department = \"procurement\"");
    let (at, problem) = fails(&source);
    assert_eq!(at, line(&source, "procurement"));
    assert!(matches!(problem, Problem::Syntax(_)), "{problem:?}");
}

#[test]
fn golden_a_quote_that_is_not_on_its_page_is_an_error() {
    let source = VALID.replace("will be rejected.", "shall be rejected.");
    assert_eq!(fails(&source), (line(&source, "id = \"R2\"") - 1, Problem::QuoteNotOnPage));
}

#[test]
fn golden_a_question_about_an_unknown_requirement_is_an_error() {
    let source = VALID.replace("requirement = \"R2\"\nexpect", "requirement = \"R9\"\nexpect");
    assert_eq!(fails(&source), (line(&source, "id = \"Q2\"") - 1, Problem::UnknownRequirement(String::from("R9"))));
}

#[test]
fn golden_a_decoy_must_expect_not_found() {
    let source = VALID.replace("expect = \"not_found\"", "expect = \"not_met\"");
    assert_eq!(fails(&source), (line(&source, "id = \"D1\"") - 1, Problem::DecoyNotNotFound));
    let source = VALID.replace("expect = \"met\"", "expect = \"not_found\"");
    assert_eq!(fails(&source), (line(&source, "id = \"Q2\"") - 1, Problem::FoundExpectsNotFound));
}

#[test]
fn t_03_an_expected_met_with_evidence_expired_by_asked_on_is_an_error() {
    let source = VALID.replace("expect = \"not_met\"", "expect = \"met\"");
    let expected =
        Problem::ExpectDisagreesWithEvidence { expected: ExpectedStatus::Met, implied: ExpectedStatus::NotMet };
    assert_eq!(fails(&source), (line(&source, "id = \"Q1\"") - 1, expected));
}

#[test]
fn golden_evidence_expired_before_receipt_is_an_error() {
    let source = VALID.replace("expires_on = 2027-02-01", "expires_on = 2027-01-10");
    assert_eq!(fails(&source), (line(&source, "claim = \"met\"") - 2, Problem::ExpiredOnReceipt));
}

#[test]
fn golden_pass_fail_needs_mandatory() {
    let source = VALID.replace("mandatory = true\npass_fail = true", "mandatory = false\npass_fail = true");
    assert_eq!(fails(&source), (line(&source, "id = \"R2\"") - 1, Problem::PassFailNotMandatory));
}

#[test]
fn golden_a_duplicate_id_is_an_error() {
    let source = VALID.replace("id = \"Q2\"", "id = \"Q1\"");
    assert_eq!(
        fails(&source),
        (line(&source, "ask = \"Do we need a bid bond") - 2, Problem::DuplicateId(String::from("Q1")))
    );
}

#[test]
fn golden_a_date_with_a_time_is_an_error() {
    let source = VALID.replace("asked_on = 2027-02-15", "asked_on = 2027-02-15T10:00:00");
    assert_eq!(fails(&source), (line(&source, "asked_on"), Problem::NotADate));
}

#[test]
fn golden_an_addendum_must_name_an_earlier_document() {
    let source = VALID.replace("amends = \"itt\"", "amends = \"add-1\"");
    assert_eq!(fails(&source), (line(&source, "id = \"add-1\"") - 1, Problem::AmendsNotEarlierDocument));
    let source = VALID.replace("scope = \"partial\"\n", "");
    assert_eq!(fails(&source), (line(&source, "id = \"add-1\"") - 1, Problem::AddendumIncomplete));
}

#[test]
fn golden_a_tender_without_a_decoy_is_an_error() {
    let source = VALID.replace(
        "[[question]]\nid = \"D1\"\nask = \"Is a parent company guarantee required?\"\nexpect = \"not_found\"\n",
        "",
    );
    assert_eq!(fails(&source).1, Problem::TooFewCases);
}

fn write_tender(root: &std::path::Path, name: &str, pages: &[(&str, &str)]) -> std::path::PathBuf {
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("golden.toml"), VALID).unwrap();
    for (file, text) in pages {
        let path = folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    folder
}

#[test]
fn golden_page_files_load_in_page_order_and_a_gap_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    let good =
        write_tender(root.path(), "t01", &[("itt/01.txt", PAGE_1), ("itt/2.txt", PAGE_2), ("add-1/1.txt", ADDENDUM)]);
    let golden = load_tender(&good).unwrap();
    assert_eq!(golden.id, "t01");
    assert_eq!(golden.documents[0].pages[1].text, PAGE_2);

    let gap =
        write_tender(root.path(), "t02", &[("itt/1.txt", PAGE_1), ("itt/3.txt", PAGE_2), ("add-1/1.txt", ADDENDUM)]);
    let error = load_tender(&gap).unwrap_err();
    assert_eq!(error.at, Location::Pages { document: String::from("itt"), entry: String::from("2.txt") });
    assert_eq!(error.problem, Problem::PageMissing(2));

    let stray =
        write_tender(root.path(), "t03", &[("itt/1.txt", PAGE_1), ("itt/notes.md", ""), ("add-1/1.txt", ADDENDUM)]);
    assert_eq!(load_tender(&stray).unwrap_err().problem, Problem::PageFileName);
}

#[test]
fn golden_a_set_reads_every_folder_and_fails_on_a_broken_one() {
    let root = tempfile::tempdir().unwrap();
    write_tender(root.path(), "t01", &[("itt/1.txt", PAGE_1), ("itt/2.txt", PAGE_2), ("add-1/1.txt", ADDENDUM)]);
    assert_eq!(load_set(root.path(), Set::Smoke).unwrap().len(), 1);
    std::fs::create_dir_all(root.path().join("t02")).unwrap();
    let error = load_set(root.path(), Set::Full).unwrap_err();
    assert_eq!((error.tender.as_str(), &error.problem), ("t02", &Problem::Io(std::io::ErrorKind::NotFound)));
}
