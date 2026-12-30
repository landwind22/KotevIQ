//! The blind test of a released bid: what an evaluator gets, and what comes of the sheet (FR-100, ADR-0094).
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::path::Path;

use common::{
    Pc, Team, answer, docx_text, finance_section, gate, hse_section, make_ready, open_tender, pack_parts, propose_text,
    released_text,
};
use kotev_desktop::ErrorCode;
use kotev_desktop::blind_test::{BlindScoreView, BlindSheetView, BlindTestState, BlindTestView, PackLanguage};
use kotev_desktop::doubts::Finding;
use kotev_domain::event::{EventBody, OutcomeRecorded};
use kotev_domain::ids::WorkpackId;
use kotev_domain::tender::{AiOutput, Binding, DoubtKind, Outcome};
use kotev_testkit::fixtures::{id, text};
use kotev_worker_client::MAX_DOCX_PARAGRAPHS;

const POLISHED: &str = "The bidder has held certificate HS-4471 since 2024.";
const GAP: u16 = 1_000;

const DRAFT: &str = "6.1 Our ISO 45001 certificate is attached.\n6.2 The HSE plan covers emergency response.";

/// A tender whose bid is ready to go out, without a text of Final Polish.
fn ready(team: &Team) -> WorkpackId {
    ready_with(team, DRAFT)
}

fn ready_with(team: &Team, hse: &str) -> WorkpackId {
    let wp = open_tender(team);
    answer(&team.hse_lead, wp, hse_section(), hse, &[]);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    make_ready(team, wp);
    wp
}

/// The same tender, released with one text of Final Polish.
fn released(team: &Team) -> WorkpackId {
    let wp = ready(team);
    release_with(team, wp, POLISHED);
    wp
}

fn release_with(team: &Team, wp: WorkpackId, polished: &str) {
    propose_text(&team.authority, wp, gate(&team.hse_lead, hse_section()), id(930), polished);
    let authority = team.authority.app();
    authority.decide_suggestion(wp, id(930), true, "The draft names no certificate").unwrap();
    authority.release_bid(wp).unwrap();
}

/// The paragraphs of a version, as an evaluator sees them.
fn paragraphs(version: &str) -> Vec<String> {
    let text_of = |paragraph: &str| {
        let runs = paragraph.split("<w:t").skip(1).filter_map(|run| run.split_once('>')?.1.split_once("</w:t>"));
        runs.map(|(text, _)| text).collect::<String>()
    };
    version.split("</w:p>").map(text_of).filter(|text| !text.is_empty()).collect()
}

fn test_of(pc: &Pc, wp: WorkpackId) -> BlindTestView {
    pc.app().pilot_metrics(wp).unwrap().blind_test
}

fn scores(pc: &Pc, wp: WorkpackId) -> Vec<BlindScoreView> {
    pc.app().pilot_metrics(wp).unwrap().blind_scores
}

/// What an evaluator finds in the pack.
#[derive(Debug, PartialEq)]
struct Pack {
    names: Vec<String>,
    versions: [String; 2],
    sheet: String,
}

impl Pack {
    fn saved(pc: &Pc, wp: WorkpackId, evaluator: u8, gap: u16, language: PackLanguage) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let to = folder.path().join("pack.zip");
        pc.app().save_blind_pack(wp, evaluator, gap, language, &to).unwrap();
        let parts = pack_parts(&fs::read(&to).unwrap());
        let sheet = parts.iter().find(|(name, _)| Path::new(name).extension().is_some_and(|e| e == "csv")).unwrap();
        Self {
            names: parts.iter().map(|(name, _)| name.clone()).collect(),
            versions: [docx_text(&parts[1].1), docx_text(&parts[2].1)],
            sheet: String::from_utf8(sheet.1.clone()).unwrap(),
        }
    }

    /// Whether the text of Final Polish stands in the first and in the second version.
    fn is_polished(&self) -> [bool; 2] {
        self.versions.each_ref().map(|version| version.contains(POLISHED))
    }

    /// The sheet as it comes back when each clause gets `original` for the one version and `polished` for the other.
    fn filled(&self, original: &str, polished: &str) -> String {
        let marks = self.is_polished().map(|is_polished| if is_polished { polished } else { original });
        let empty = ",\"\",\"\",\"\"";
        self.sheet.replace(empty, &format!(",{},{},seen it", marks[0], marks[1]))
    }
}

fn read_back(pc: &Pc, wp: WorkpackId, sheet: &str) -> BlindSheetView {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("back.csv");
    fs::write(&path, sheet).unwrap();
    pc.app().read_blind_sheet(wp, &path).unwrap()
}

#[test]
fn fr_100_two_evaluators_read_both_versions_in_opposite_order_and_nothing_says_which_is_which() {
    let team = Team::enrolled();
    let wp = released(&team);
    assert_eq!(
        test_of(&team.authority, wp),
        BlindTestView { state: BlindTestState::Ready, agreed_gap_bp: None, scored: Vec::new(), has_packs: false }
    );
    let packs = [1, 2].map(|evaluator| Pack::saved(&team.authority, wp, evaluator, GAP, PackLanguage::En));
    let [first, second] = &packs;
    assert_ne!(first.is_polished(), second.is_polished());
    for pack in &packs {
        assert_eq!(
            pack.names,
            ["Read me first.txt", "1 First version.docx", "2 Second version.docx", "Score sheet.csv"]
        );
        assert_ne!(pack.is_polished()[0], pack.is_polished()[1], "one version is as the leads wrote it");
        for version in &pack.versions {
            assert!(
                version.contains("6.2 The HSE plan covers emergency response.") && version.contains("FINANCE-TEXT")
            );
            for telling in ["w:ins", "Authority", "olish", "iso-45001.txt", "[Clause"] {
                assert!(!version.contains(telling), "{telling} tells the versions apart");
            }
        }
        let polished = &pack.versions[usize::from(!pack.is_polished()[0])];
        let at = |words: &str| polished.find(words).unwrap();
        assert!(at("6.1 Our ISO") < at(POLISHED) && at(POLISHED) < at("6.2 The HSE"), "it stands with its clause");
        assert!(pack.sheet.contains("The bidder shall hold a valid ISO 45001 certificate"));
        assert!(!pack.sheet.contains("olish") && !pack.sheet.contains('%'));
    }
    assert!(!first.sheet.contains(second.sheet.lines().next().unwrap()), "each sheet has its own code");

    // An evaluator may hold the pack already, so a later one is the same, and the agreed gap stands.
    assert_eq!(&Pack::saved(&team.authority, wp, 1, 5_000, PackLanguage::En), first);
    let test = test_of(&team.authority, wp);
    assert_eq!((test.agreed_gap_bp, test.has_packs), (Some(GAP), true));
    let french = Pack::saved(&team.authority, wp, 1, GAP, PackLanguage::Fr);
    assert_eq!(french.names[3], "Feuille de notes.csv");
    assert_eq!(french.is_polished(), first.is_polished());
}

#[test]
fn fr_100_a_sheet_that_comes_back_stands_beside_the_score_of_the_day_of_the_release() {
    let team = Team::enrolled();
    let wp = released(&team);
    let pc = &team.authority;
    let packs = [1, 2].map(|evaluator| Pack::saved(pc, wp, evaluator, GAP, PackLanguage::En));

    assert_eq!(read_back(pc, wp, "Budget,2027\r\n1,a,b,2,2\r\n"), BlindSheetView::NotOurs);
    let clauses = u32::try_from(packs[0].sheet.lines().count() - 3).unwrap();
    assert!(clauses >= 5);
    let all = (1..=clauses).collect();
    assert_eq!(read_back(pc, wp, &packs[0].sheet), BlindSheetView::Unfinished { rows: all });
    assert_eq!(scores(pc, wp), [], "an unfinished sheet counts for nothing");

    assert_eq!(read_back(pc, wp, &packs[0].filled("0", "1")), BlindSheetView::Recorded { evaluator: 1 });
    // The evaluator corrects the sheet, and the other one never found an answer.
    assert_eq!(read_back(pc, wp, &packs[0].filled("1", "2")), BlindSheetView::Recorded { evaluator: 1 });
    assert_eq!(read_back(pc, wp, &packs[1].filled("1", "0")), BlindSheetView::Recorded { evaluator: 2 });
    let score = |evaluator, polished_bp, is_within_gap, no_answer_found| BlindScoreView {
        tender_id: wp,
        title: "Gas Pipeline EPC, Lot 2".to_owned(),
        round: 1,
        evaluator,
        original_bp: 5_000,
        polished_bp,
        rail_bp: 10_000,
        agreed_gap_bp: GAP,
        is_within_gap,
        no_answer_found,
    };
    let expected = [score(1, 10_000, true, 0), score(2, 0, false, clauses)];
    assert_eq!(scores(pc, wp), expected);
    assert_eq!(test_of(pc, wp).scored, [1, 2]);
    assert_eq!(pc.app().pilot_metrics(wp).unwrap().dataset_kind, "pilot");

    let log = pc.app().export_audit_log_json().unwrap();
    assert_eq!(["BlindPackMade", "BlindSheetRead"].map(|event| log.matches(event).count()), [2, 3]);

    let bundle = pc.app().export_analytics_bundle(wp, "json").unwrap().payload;
    assert!(bundle.contains("\"no_answer_found\": 0") && !bundle.contains("Gas Pipeline"), "C-19: no title leaves");
    let bundle = pc.app().export_analytics_bundle(wp, "csv").unwrap().payload;
    assert!(bundle.contains(&format!("blind_test,{wp}:1:2,no_answer_found,{clauses}\n")));

    // The packs go with the tender. What came of them stays, as the archive does.
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 3650 };
    pc.app().execute(wp, EventBody::OutcomeRecorded(close)).unwrap();
    pc.app().request_early_shred(wp, &team.kit[2], &team.kit[0]).unwrap();
    team.sync_all();
    assert_eq!(pc.store().blind_packs(wp).unwrap(), []);
    assert_eq!(pc.store().blind_scores().unwrap().len(), 2);
}

#[test]
fn fr_100_there_is_no_test_before_the_release_or_when_final_polish_changed_nothing() {
    let team = Team::enrolled();
    let wp = ready(&team);
    let authority = team.authority.app();
    assert_eq!(test_of(&team.authority, wp).state, BlindTestState::NotReleased);
    assert_eq!(authority.blind_pack_file_name(wp, 1).unwrap_err().code, ErrorCode::Refused);
    authority.release_bid(wp).unwrap();
    assert_eq!(test_of(&team.authority, wp).state, BlindTestState::Unchanged);
    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("pack.zip");
    let refused = authority.save_blind_pack(wp, 1, GAP, PackLanguage::En, &to).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Refused);
    assert!(!to.exists());
}

/// A lead breaks a sentence over several lines. A text between those would show which version is which.
#[test]
fn fr_100_an_inserted_text_stands_between_two_paragraphs_and_looks_like_them() {
    let polished_of = |draft: &str, polished: &str| {
        let team = Team::enrolled();
        let wp = ready_with(&team, draft);
        release_with(&team, wp, polished);
        let pack = Pack::saved(&team.authority, wp, 1, GAP, PackLanguage::En);
        for version in &pack.versions {
            assert!(!version.contains("<w:br"), "a line break inside a paragraph stands in one version only");
        }
        paragraphs(&pack.versions[usize::from(!pack.versions[0].contains("HS-4471"))])
    };
    let wrapped = "6.1 Our ISO 45001 certificate was issued in May 2026 and\ncovers every yard that we run, the crews\n\
                   that work under our supervision.\nThe plan covers emergency response.";
    let found = polished_of(wrapped, POLISHED);
    let at = found.iter().position(|paragraph| paragraph == POLISHED).unwrap();
    assert_eq!(
        &found[at - 1..=at + 1],
        ["that work under our supervision.", POLISHED, "The plan covers emergency response."]
    );

    let headed = "6.1 Certificates\nISO 45001 certificate, attached\n6.2 Emergency response\nThe plan covers it";
    let found = polished_of(headed, "Certificate HS-4471 is valid.\nIt covers each yard.");
    let at = found.iter().position(|paragraph| paragraph == "6.2 Emergency response").unwrap();
    assert_eq!(&found[at - 2..at], ["Certificate HS-4471 is valid.", "It covers each yard."]);
}

/// The bid that went out holds a text for a section that nobody drafted.
#[test]
fn fr_100_a_text_for_a_section_without_a_draft_is_in_the_pack() {
    let team = Team::enrolled();
    let wp = open_tender(&team);
    answer(&team.finance_lead, wp, finance_section(), "FINANCE-TEXT", &[]);
    team.sync_all();
    make_ready(&team, wp);
    release_with(&team, wp, POLISHED);
    let pack = Pack::saved(&team.authority, wp, 1, GAP, PackLanguage::En);
    assert_ne!(pack.is_polished()[0], pack.is_polished()[1]);
}

#[test]
fn fr_100_a_text_that_no_line_of_the_sheet_asks_about_makes_no_test() {
    let team = Team::enrolled();
    let wp = ready(&team);
    let (authority, req_id) = (team.authority.app(), gate(&team.hse_lead, hse_section()));
    let why = || text("Page 1 says should");
    let desk = authority.raise_doubt(wp, req_id, AiOutput::Reading, DoubtKind::WrongMeaning, why()).unwrap();
    let quote = text("The bidder should hold a valid ISO 45001 certificate.");
    let corrected = Finding::Corrected { quote: quote.clone(), binding: Binding::Optional };
    let desk = authority.settle_doubt(wp, desk.doubts[0].doubt_id, corrected, &why()).unwrap();
    let optional = desk.requirements.iter().find(|r| r.quote == quote).unwrap().req_id;
    propose_text(&team.authority, wp, optional, id(930), POLISHED);
    authority.decide_suggestion(wp, id(930), true, "The draft names no certificate").unwrap();
    authority.release_bid(wp).unwrap();
    assert!(released_text(authority, wp).contains(POLISHED));
    assert_eq!(test_of(&team.authority, wp).state, BlindTestState::Unchanged);
}

#[test]
fn fr_100_a_pack_that_could_not_be_saved_leaves_the_agreed_difference_open() {
    let team = Team::enrolled();
    let wp = released(&team);
    let folder = tempfile::tempdir().unwrap();
    let too_long = folder.path().join(format!("{}.zip", "a".repeat(300)));
    let save = |to: &Path| team.authority.app().save_blind_pack(wp, 1, GAP, PackLanguage::En, to);
    assert_eq!(save(&too_long).unwrap_err().code, ErrorCode::Unavailable);
    assert_eq!(save(&folder.path().join("gone").join("pack.zip")).unwrap_err().code, ErrorCode::Unavailable);
    // The last step of a save gives the file its name, and a folder already has this one.
    let taken = folder.path().join("taken.zip");
    fs::create_dir(&taken).unwrap();
    assert_eq!(save(&taken).unwrap_err().code, ErrorCode::Unavailable);
    let test = test_of(&team.authority, wp);
    assert_eq!((test.agreed_gap_bp, test.has_packs), (None, false));
    let log = team.authority.app().export_audit_log_json().unwrap();
    assert_eq!(log.matches("BlindPackMade").count(), 2, "no pack can leave before the log names it");
    let pack = Pack::saved(&team.authority, wp, 1, 500, PackLanguage::En);
    assert_eq!(test_of(&team.authority, wp).agreed_gap_bp, Some(500));
    // A second copy that fails takes nothing from the pack that went out.
    assert_eq!(save(&taken).unwrap_err().code, ErrorCode::Unavailable);
    assert_eq!(&Pack::saved(&team.authority, wp, 1, GAP, PackLanguage::En), &pack);
    assert_eq!(test_of(&team.authority, wp).agreed_gap_bp, Some(500));
}

/// The worker puts 5,000 paragraphs in a document. A longer bid goes out, so it can be tested too.
#[test]
fn fr_100_a_long_bid_travels_as_two_plain_texts() {
    let team = Team::enrolled();
    let line = "The crew wears a helmet.\n";
    let wp = ready_with(&team, &format!("{DRAFT}\n{}", line.repeat(MAX_DOCX_PARAGRAPHS)));
    release_with(&team, wp, POLISHED);
    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("pack.zip");
    team.authority.app().save_blind_pack(wp, 1, GAP, PackLanguage::En, &to).unwrap();
    let parts = pack_parts(&fs::read(&to).unwrap());
    assert_eq!([parts[1].0.as_str(), parts[2].0.as_str()], ["1 First version.txt", "2 Second version.txt"]);
}

/// The lead sent the bid back and wrote another draft, and then the tender was withdrawn. Nobody received that draft.
#[test]
fn fr_100_a_bid_that_was_sent_back_has_no_test_and_its_sheets_still_count() {
    let team = Team::enrolled();
    let wp = released(&team);
    let pc = &team.authority;
    let pack = Pack::saved(pc, wp, 1, GAP, PackLanguage::En);
    team.sync_all();
    let lead = team.hse_lead.app();
    let approval_id = lead.my_section(wp, None).unwrap().release.unwrap().approval_id;
    lead.review_release(wp, hse_section(), approval_id, false).unwrap();
    lead.publish_version(wp, hse_section(), b"HSE-SECOND-TEXT").unwrap();
    team.sync_all();
    let reopened =
        BlindTestView { state: BlindTestState::NotReleased, agreed_gap_bp: None, scored: Vec::new(), has_packs: true };
    assert_eq!(test_of(pc, wp), reopened);
    let close = OutcomeRecorded { because: None, outcome: Outcome::Withdrawn, retention_days: 3650 };
    pc.app().execute(wp, EventBody::OutcomeRecorded(close)).unwrap();
    assert_eq!(test_of(pc, wp), reopened);
    assert_eq!(pc.app().blind_pack_file_name(wp, 2).unwrap_err().code, ErrorCode::Refused);
    assert_eq!(read_back(pc, wp, &pack.filled("1", "2")), BlindSheetView::Recorded { evaluator: 1 });
}

#[test]
fn c_10_only_the_authority_makes_packs_and_reads_sheets() {
    let team = Team::enrolled();
    let wp = released(&team);
    team.sync_all();
    let folder = tempfile::tempdir().unwrap();
    let to = folder.path().join("pack.zip");
    for pc in [&team.hse_lead, &team.bid_manager] {
        let app = pc.app();
        assert_eq!(app.blind_pack_file_name(wp, 1).unwrap_err().code, ErrorCode::NotAllowed);
        assert_eq!(app.save_blind_pack(wp, 1, GAP, PackLanguage::En, &to).unwrap_err().code, ErrorCode::NotAllowed);
        assert_eq!(app.read_blind_sheet(wp, &to).unwrap_err().code, ErrorCode::NotAllowed);
    }
    let authority = team.authority.app();
    for (evaluator, gap) in [(0, GAP), (3, GAP), (1, 0), (1, 10_001)] {
        let refused = authority.save_blind_pack(wp, evaluator, gap, PackLanguage::En, &to).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Invalid);
    }
    assert!(!to.exists());
    assert_eq!(team.authority.store().blind_packs(wp).unwrap(), [], "a refused request draws nothing");
    assert_eq!(
        authority.blind_pack_file_name(wp, 2).unwrap(),
        "Gas Pipeline EPC, Lot 2 - evaluator 2.zip",
        "the name says nothing about the versions"
    );
}
