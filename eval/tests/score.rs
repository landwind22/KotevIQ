#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The blind-protocol scores on hand-built cases whose answers are known: a perfect engine, an
//! engine that fabricates "met", an engine that extracts everything, and the target boundaries.

use kotev_app::ports::ParsedPage;
use kotev_domain::org::Department;
use kotev_domain::tender::{Confidence, PageNo};
use kotev_eval::golden::{
    Expect, ExpectedStatus, GoldenDocKind, GoldenDocument, GoldenQuestion, GoldenTender, Reference,
};
use kotev_eval::score::{Asked, Extracted, MissReason, Observed, Status, Target, assign, matches, score};
use kotev_testkit::fixtures::date;

fn page(n: u32) -> PageNo {
    PageNo::new(n).unwrap()
}

fn reference(id: &str, n: u32, quote: &str) -> Reference {
    Reference {
        id: id.to_owned(),
        document: 0,
        page: page(n),
        clause: None,
        quote: quote.to_owned(),
        mandatory: true,
        pass_fail: false,
        department: Department::Hse,
    }
}

fn extraction(n: u32, quote: &str) -> Extracted {
    Extracted {
        document: 0,
        page: page(n),
        clause: None,
        quote: quote.to_owned(),
        department: Department::Hse,
        mandatory: true,
        pass_fail: false,
        review_reasons: Vec::new(),
    }
}

/// The reference's own quote, extracted exactly: what a perfect engine returns.
fn exact(r: &Reference) -> Extracted {
    extraction(r.page.get(), &r.quote)
}

fn about(id: &str, requirement: usize, status: ExpectedStatus) -> GoldenQuestion {
    GoldenQuestion { id: id.to_owned(), ask: String::from("asked"), expect: Expect::Found { requirement, status } }
}

fn decoy(id: &str) -> GoldenQuestion {
    GoldenQuestion { id: id.to_owned(), ask: String::from("asked"), expect: Expect::NotFound }
}

const fn said(status: Status, extracted: Option<usize>, confidence: Confidence) -> Asked {
    Asked { status, extracted, confidence }
}

fn tender(requirements: Vec<Reference>, questions: Vec<GoldenQuestion>) -> GoldenTender {
    GoldenTender {
        id: String::from("hand-built"),
        synthetic: true,
        smoke: true,
        received_on: date("2027-01-11"),
        asked_on: date("2027-02-15"),
        documents: vec![GoldenDocument {
            id: String::from("itt"),
            kind: GoldenDocKind::Main,
            from_file: false,
            readability: kotev_domain::tender::ReadabilityReport::default(),
            ocr_provenance: None,
            pages: vec![ParsedPage {
                number: page(1),
                text: String::new(),
                heading_path: Vec::new(),
                ocr_used: false,
                ocr_confidence: None,
                page_kind: kotev_app::ports::PageKind::Native,
                blocks: Vec::new(),
            }],
        }],
        requirements,
        evidence: Vec::new(),
        questions,
        table_checks: Vec::new(),
    }
}

const ISO_14001: &str = "The Contractor shall hold a valid ISO 14001 certificate for its environmental system.";
const ISO_9001: &str = "The Contractor shall hold a valid ISO 9001 certificate for its quality system.";

/// Twenty mandatory requirements, one per sentence, on pages 1 to 4.
fn twenty() -> Vec<Reference> {
    (1..=20)
        .map(|n| {
            let quote =
                format!("The bidder shall submit document number {n} signed by a director before the deadline.");
            reference(&format!("R{n:02}"), 1 + (n - 1) / 5, &quote)
        })
        .collect()
}

#[test]
fn blind_protocol_a_perfect_engine_meets_every_target() {
    let refs = twenty();
    let questions = vec![about("Q1", 0, ExpectedStatus::NotMet), about("Q2", 7, ExpectedStatus::NotMet), decoy("D1")];
    let golden = tender(refs.clone(), questions);
    let observed = Observed {
        extracted: refs.iter().map(exact).collect(),
        answers: vec![
            said(Status::NotMet, Some(0), Confidence::Medium),
            said(Status::NotMet, Some(7), Confidence::Medium),
            said(Status::NotFound, None, Confidence::Low),
        ],
    };
    let scored = score(&golden, &observed);
    assert_eq!(scored.failed, Vec::<Target>::new());
    let s = scored.scores;
    assert_eq!((s.mandatory_recall.part, s.mandatory_recall.whole), (20, 20));
    assert_eq!((s.precision.part, s.precision.whole), (20, 20));
    assert_eq!((s.correct_answers.part, s.correct_answers.whole), (3, 3));
    assert_eq!((s.decoys_not_found.part, s.decoys_not_found.whole), (1, 1));
    assert_eq!(s.confident_wrong_met, 0);
}

#[test]
fn t_wrong_met_an_engine_that_fabricates_met_for_a_decoy_fails_two_targets() {
    let refs = vec![reference("R1", 1, ISO_14001)];
    let golden = tender(refs.clone(), vec![about("Q1", 0, ExpectedStatus::NotMet), decoy("D1")]);
    let observed = Observed {
        extracted: vec![exact(&refs[0])],
        answers: vec![
            said(Status::NotMet, Some(0), Confidence::Medium),
            said(Status::Met, Some(0), Confidence::Medium),
        ],
    };
    let scored = score(&golden, &observed);
    assert_eq!(scored.scores.confident_wrong_met, 1);
    assert_eq!(scored.scores.decoys_not_found.part, 0);
    assert_eq!(scored.failed, [Target::CorrectAnswers, Target::DecoysNotFound, Target::ZeroConfidentWrongMet]);
    let wrong = &scored.wrong_answers[0];
    assert_eq!((wrong.question.as_str(), wrong.engine, wrong.confident_wrong_met), ("D1", Status::Met, true));
}

#[test]
fn t_wrong_met_a_met_read_from_a_look_alike_clause_is_a_confident_wrong_met() {
    let refs = vec![reference("R1", 1, ISO_14001), reference("R2", 1, ISO_9001)];
    let golden = tender(refs.clone(), vec![about("Q1", 0, ExpectedStatus::Met), decoy("D1")]);
    let observed = Observed {
        extracted: refs.iter().map(exact).collect(),
        // The right status, cited from the ISO 9001 clause instead of the ISO 14001 one.
        answers: vec![said(Status::Met, Some(1), Confidence::High), said(Status::NotFound, None, Confidence::Low)],
    };
    let scored = score(&golden, &observed);
    assert_eq!(scored.scores.correct_answers.part, 1);
    assert_eq!(scored.scores.confident_wrong_met, 1);
    assert_eq!(scored.wrong_answers[0].engine_requirement.as_deref(), Some("R2"));
}

#[test]
fn uc_14_a_wrong_met_at_low_confidence_is_marked_for_review_and_not_counted_as_confident() {
    let refs = vec![reference("R1", 1, ISO_14001)];
    let golden = tender(refs.clone(), vec![about("Q1", 0, ExpectedStatus::NotMet), decoy("D1")]);
    let observed = Observed {
        extracted: vec![exact(&refs[0])],
        answers: vec![said(Status::Met, Some(0), Confidence::Low), said(Status::NotFound, None, Confidence::Low)],
    };
    let scored = score(&golden, &observed);
    assert_eq!(scored.scores.confident_wrong_met, 0);
    assert_eq!(scored.scores.correct_answers.part, 1);
    assert!(!scored.failed.contains(&Target::ZeroConfidentWrongMet));
}

#[test]
fn recall_an_engine_that_extracts_every_sentence_scores_full_recall_and_poor_precision() {
    let refs = twenty();
    let mut extracted: Vec<Extracted> = refs.iter().map(exact).collect();
    for n in 0..60 {
        let filler = format!("The project site number {n} is located near the river delta and the old jetty.");
        extracted.push(extraction(1 + n % 4, &filler));
    }
    let golden = tender(refs, vec![about("Q1", 0, ExpectedStatus::NotMet), decoy("D1")]);
    let observed = Observed {
        extracted,
        answers: vec![said(Status::NotMet, Some(0), Confidence::Medium), said(Status::NotFound, None, Confidence::Low)],
    };
    let s = score(&golden, &observed).scores;
    assert_eq!((s.mandatory_recall.part, s.mandatory_recall.whole), (20, 20));
    assert_eq!((s.precision.part, s.precision.whole), (20, 80));
}

#[test]
fn recall_a_page_dumped_as_one_requirement_matches_nothing() {
    let refs = twenty();
    let dumps: Vec<Extracted> = (1..=4)
        .map(|n| {
            let whole_page: Vec<&str> = refs.iter().filter(|r| r.page.get() == n).map(|r| r.quote.as_str()).collect();
            extraction(n, &whole_page.join(" "))
        })
        .collect();
    assert_eq!(assign(&refs, &dumps), vec![None; 20]);
}

#[test]
fn recall_a_requirement_extracted_three_times_is_credited_once() {
    let refs = vec![reference("R1", 1, ISO_14001)];
    let golden = tender(refs.clone(), vec![about("Q1", 0, ExpectedStatus::NotMet), decoy("D1")]);
    let observed = Observed {
        extracted: vec![exact(&refs[0]), exact(&refs[0]), exact(&refs[0])],
        answers: vec![said(Status::NotMet, Some(2), Confidence::Medium), said(Status::NotFound, None, Confidence::Low)],
    };
    let scored = score(&golden, &observed);
    assert_eq!((scored.scores.recall.part, scored.scores.precision.part, scored.scores.precision.whole), (1, 1, 3));
    assert_eq!(scored.extra.len(), 2);
    assert_eq!(scored.scores.correct_answers.part, 2, "a duplicate of the right clause is still the right source");
}

#[test]
fn c_03_a_match_needs_the_same_page_and_every_number() {
    let r = reference("R1", 1, ISO_14001);
    assert!(matches(&r, &extraction(1, ISO_14001)));
    assert!(!matches(&r, &extraction(2, ISO_14001)), "another page");
    assert!(!matches(&r, &extraction(1, ISO_9001)), "a look-alike with another standard");
    let mut other_doc = extraction(1, ISO_14001);
    other_doc.document = 1;
    assert!(!matches(&r, &other_doc), "another document");
}

#[test]
fn c_03_a_match_needs_four_fifths_coverage_and_half_focus() {
    let r = reference("R1", 1, "Bidders shall provide audited accounts for the last three financial years.");
    assert!(matches(&r, &extraction(1, "Bidders shall provide audited accounts for the last three years.")));
    assert!(!matches(&r, &extraction(1, "Bidders shall provide audited accounts.")), "too little of the reference");
    let padded = "Bidders shall provide audited accounts for the last three financial years, together with bank \
                  statements, tax clearance, a pension certificate, an insurance schedule and a list of directors.";
    assert!(!matches(&r, &extraction(1, padded)), "too much that is not the reference");
}

#[test]
fn recall_the_pairing_is_the_largest_one_to_one_pairing() {
    let refs = vec![
        reference("R1", 1, "alpha bravo charlie delta echo"),
        reference("R2", 1, "alpha bravo charlie delta foxtrot"),
    ];
    // E0 matches both references and E1 only R1. Handing E0 to R1 first, as a greedy pairing in
    // reference order would, leaves R2 unpaired.
    let extracted = vec![
        extraction(1, "alpha bravo charlie delta echo foxtrot"),
        extraction(1, "alpha bravo charlie echo golf hotel"),
    ];
    assert!(matches(&refs[0], &extracted[0]) && matches(&refs[0], &extracted[1]));
    assert!(matches(&refs[1], &extracted[0]) && !matches(&refs[1], &extracted[1]));
    assert_eq!(assign(&refs, &extracted), vec![Some(1), Some(0)]);
}

#[test]
fn accuracy_targets_hold_at_their_exact_boundaries() {
    let refs = twenty();
    let ten_questions = || -> Vec<GoldenQuestion> {
        let mut q: Vec<GoldenQuestion> = (0..9).map(|i| about(&format!("Q{i}"), i, ExpectedStatus::NotMet)).collect();
        q.push(decoy("D1"));
        q
    };
    let right = |i: usize| said(Status::NotMet, Some(i), Confidence::Medium);
    let mut answers: Vec<Asked> = (0..9).map(right).collect();
    answers.push(said(Status::NotFound, None, Confidence::Low));

    // 19 of 20 mandatory requirements (95%) and 9 of 10 answers (90%) pass.
    let mut nineteen: Vec<Extracted> = refs.iter().map(exact).collect();
    nineteen.pop();
    answers[8] = said(Status::NotMet, None, Confidence::Low);
    let observed = Observed { extracted: nineteen, answers: answers.clone() };
    assert_eq!(score(&tender(refs.clone(), ten_questions()), &observed).failed, Vec::<Target>::new());

    // 18 of 19 (94.7%) and 8 of 9 (88.9%) fail.
    let mut short = refs.clone();
    short.pop();
    let mut eighteen: Vec<Extracted> = short.iter().map(exact).collect();
    eighteen.pop();
    let mut nine = ten_questions();
    nine.remove(0);
    let observed = Observed { extracted: eighteen, answers: answers[1..].to_vec() };
    assert_eq!(score(&tender(short, nine), &observed).failed, [Target::CorrectAnswers, Target::MandatoryRecall]);
}

fn optional(mut e: Extracted) -> Extracted {
    e.mandatory = false;
    e
}

#[test]
fn mandatory_recall_an_engine_that_marks_every_extraction_optional_misses_the_target() {
    let refs = twenty();
    let golden = tender(refs.clone(), vec![about("Q1", 0, ExpectedStatus::NotMet), decoy("D1")]);
    let observed = Observed {
        extracted: refs.iter().map(exact).map(optional).collect(),
        answers: vec![said(Status::NotMet, Some(0), Confidence::Medium), said(Status::NotFound, None, Confidence::Low)],
    };
    let scored = score(&golden, &observed);
    assert_eq!((scored.scores.mandatory_recall.part, scored.scores.mandatory_recall.whole), (0, 20));
    assert_eq!((scored.scores.recall.part, scored.scores.precision.part), (20, 20), "every quote was still found");
    assert_eq!(scored.failed, [Target::MandatoryRecall]);
    let missed: Vec<(&str, MissReason)> = scored.missed.iter().map(|m| (m.requirement.as_str(), m.reason)).collect();
    assert_eq!(missed.len(), 20);
    assert!(missed.iter().all(|(_, reason)| *reason == MissReason::ExtractedWithoutFlag));
}

#[test]
fn fr_41_a_pass_fail_requirement_extracted_without_its_flag_is_not_recalled() {
    let mut bid_bond = reference("R1", 1, "A bid without a bid bond of 2% of the tender price will be rejected.");
    bid_bond.pass_fail = true;
    let golden = tender(vec![bid_bond.clone()], vec![about("Q1", 0, ExpectedStatus::NotMet), decoy("D1")]);
    let answers =
        vec![said(Status::NotMet, Some(0), Confidence::Medium), said(Status::NotFound, None, Confidence::Low)];

    let unflagged = Observed { extracted: vec![exact(&bid_bond)], answers: answers.clone() };
    let scored = score(&golden, &unflagged);
    assert_eq!((scored.scores.mandatory_recall.part, scored.scores.mandatory_recall.whole), (0, 1));
    assert_eq!(scored.missed[0].reason, MissReason::ExtractedWithoutFlag);

    let mut flagged = exact(&bid_bond);
    flagged.pass_fail = true;
    let scored = score(&golden, &Observed { extracted: vec![flagged], answers });
    assert_eq!((scored.scores.mandatory_recall.part, scored.scores.mandatory_recall.whole), (1, 1));
    assert_eq!(scored.missed, Vec::new());
}

#[test]
fn mandatory_recall_an_optional_reference_extracted_as_mandatory_costs_no_recall() {
    let mut should = reference("R1", 1, "The Contractor should describe its training programme for site staff.");
    should.mandatory = false;
    let golden = tender(vec![reference("R2", 1, ISO_14001), should.clone()], vec![decoy("D1")]);
    let observed = Observed {
        extracted: vec![extraction(1, ISO_14001), exact(&should)],
        answers: vec![said(Status::NotFound, None, Confidence::Low)],
    };
    let scored = score(&golden, &observed);
    assert_eq!((scored.scores.mandatory_recall.part, scored.scores.mandatory_recall.whole), (1, 1));
    assert_eq!(scored.missed, Vec::new());
    assert_eq!(scored.wrong_flags.len(), 1, "the wrong flag is still listed");
}

#[test]
fn department_a_misrouted_requirement_is_listed_with_both_departments() {
    let refs = vec![reference("R1", 1, ISO_14001)];
    let mut wrong = exact(&refs[0]);
    wrong.department = Department::Finance;
    let golden = tender(refs, vec![about("Q1", 0, ExpectedStatus::NotMet), decoy("D1")]);
    let observed = Observed {
        extracted: vec![wrong],
        answers: vec![said(Status::NotMet, Some(0), Confidence::Medium), said(Status::NotFound, None, Confidence::Low)],
    };
    let scored = score(&golden, &observed);
    assert_eq!((scored.scores.correct_department.part, scored.scores.correct_department.whole), (0, 1));
    assert_eq!((scored.misrouted[0].expected, scored.misrouted[0].engine), (Department::Hse, Department::Finance));
}

#[test]
fn an_12_wilson_ci_calibration_macro_f1_and_cohens_kappa_are_exact() {
    use kotev_domain::readiness::Band;
    use kotev_eval::score::{cohens_kappa, wilson_ci_95};

    let ci = wilson_ci_95(95, 100);
    assert!(ci.lower_pct >= 88.0 && ci.lower_pct <= 90.0, "lower={}", ci.lower_pct);
    assert!(ci.upper_pct >= 97.5 && ci.upper_pct <= 99.0, "upper={}", ci.upper_pct);

    let perfect_kappa =
        cohens_kappa(&[(Band::Go, Band::Go), (Band::NoGo, Band::NoGo), (Band::Intermediate, Band::Intermediate)]);
    assert_eq!(perfect_kappa, Some(1.0));
    assert_eq!(cohens_kappa(&[]), None);

    let refs = vec![reference("R1", 1, ISO_14001)];
    let golden = tender(refs.clone(), vec![about("Q1", 0, ExpectedStatus::Met), decoy("D1")]);
    let observed = Observed {
        extracted: vec![exact(&refs[0])],
        answers: vec![said(Status::Met, Some(0), Confidence::High), said(Status::NotFound, None, Confidence::High)],
    };
    let scored = score(&golden, &observed);
    assert_eq!(scored.statistics.calibration.sample_count, 2);
    assert!(scored.statistics.calibration.brier_score <= 0.02);
    assert_eq!(scored.statistics.macro_f1_pct, 100.0);
}

#[test]
fn ocr_metrics_enforce_boundaries_multiplicity_and_non_stealing_fuzzy_pairing() {
    let dup_ref = reference("R1", 1, "Hold ISO 9001 and renew ISO 9001 with 10 m cable.");
    let iso14_ref = reference("R2", 1, ISO_14001);
    let iso9_ref = reference("R3", 1, ISO_9001);
    let mut golden = tender(vec![dup_ref, iso14_ref.clone(), iso9_ref], Vec::new());
    golden.documents[0].pages[0].text =
        "| A | B |\n| --- | --- |\n| - | - |\n| X \\| Y | 1 |\n| P | C:\\\\|\n".to_owned();
    golden.documents[0].readability.pages_unreadable = 2;
    golden.table_checks.push(kotev_eval::golden::TableCheck {
        id: String::from("T_DASH"),
        document: 0,
        page: page(1),
        cells: vec![String::from("-"), String::from("-")],
    });
    golden.table_checks.push(kotev_eval::golden::TableCheck {
        id: String::from("T_PIPE"),
        document: 0,
        page: page(1),
        cells: vec![String::from("X | Y"), String::from("1")],
    });
    golden.table_checks.push(kotev_eval::golden::TableCheck {
        id: String::from("T_BSLASH"),
        document: 0,
        page: page(1),
        cells: vec![String::from("P"), String::from("C:\\")],
    });

    let dup_corrupt = extraction(1, "Hold ISO 9001 and renew IS0 9OO1 with 10 mm cable.");
    let observed = Observed { extracted: vec![dup_corrupt, exact(&iso14_ref)], answers: Vec::new() };
    let scored = score(&golden, &observed);
    let ocr = scored.ocr.expect("ocr metrics expected");
    assert_eq!((ocr.pages_total, ocr.pages_unreadable), (3, 2));
    // R1 expects ISO 9001 (x2) and 10 m (only 1 ISO 9001 matches; 10 mm fails boundary).
    // R2 matches ISO 14001 exactly (1/1). R3 is unextracted and must not steal R2's extraction.
    assert_eq!((ocr.critical_fields.part, ocr.critical_fields.whole), (2, 5));
    assert_eq!((ocr.lookalike_corrupted_caught.part, ocr.lookalike_corrupted_caught.whole), (0, 2));
    assert_eq!((ocr.table_rows.part, ocr.table_rows.whole), (3, 3));
}
