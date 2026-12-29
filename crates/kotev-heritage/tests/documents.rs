#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Chunking, the missing-document brief (FR-15, UC-05) and the discovery count (FR-105).

use std::collections::BTreeSet;

use kotev_app::ports::{ParsedDocument, ParsedPage};
use kotev_domain::tender::{Confidence, NonEmptyText, PageNo, Requirement, RequirementKind, RequirementStatus, Weight};
use kotev_heritage::chunking::MAX_CHUNK_CHARS;
use kotev_heritage::{FileId, RatedMatch, Rating, chunk_document, missing_brief, useful_and_forgotten};
use kotev_testkit::fixtures::{id, sha, ts};

fn page(n: u32, text: &str, headings: &[&str]) -> ParsedPage {
    ParsedPage {
        number: PageNo::new(n).unwrap(),
        text: text.to_owned(),
        heading_path: headings.iter().map(|h| (*h).to_owned()).collect(),
        ocr_used: false,
    }
}

#[test]
fn a_chunk_keeps_its_page_and_heading_path_and_never_crosses_a_page() {
    let doc = ParsedDocument {
        sha256: sha(1),
        pages: vec![
            page(1, "Method statement\nfor   welding.\n\nSecond paragraph.", &["Part 2", "Welding"]),
            page(2, "   \n", &[]),
            page(3, "Third page text.", &["Annex A"]),
        ],
        margins: String::new(),
    };
    let chunks = chunk_document(&doc);
    let summary: Vec<(u32, Vec<String>, &str)> =
        chunks.iter().map(|c| (c.page.get(), c.heading_path.clone(), c.text.as_str())).collect();
    assert_eq!(
        summary,
        [
            (1, vec!["Part 2".to_owned(), "Welding".to_owned()], "Method statement for welding.\nSecond paragraph."),
            (3, vec!["Annex A".to_owned()], "Third page text."),
        ]
    );
}

#[test]
fn long_text_is_split_into_chunks_no_longer_than_the_limit_and_loses_no_word() {
    let paragraph = (0..600).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ");
    let one_word = "x".repeat(MAX_CHUNK_CHARS * 2 + 5);
    let text = format!("{paragraph}\n\n{one_word}");
    let doc = ParsedDocument { sha256: sha(1), pages: vec![page(1, &text, &[])], margins: String::new() };
    let chunks = chunk_document(&doc);
    assert!(chunks.len() >= 4);
    assert!(chunks.iter().all(|c| c.text.chars().count() <= MAX_CHUNK_CHARS));
    let rejoined: String = chunks.iter().map(|c| c.text.replace([' ', '\n'], "")).collect();
    assert_eq!(rejoined, format!("{paragraph}{one_word}").replace(' ', ""));
}

fn requirement(clause: Option<&str>, quote: &str) -> Requirement {
    Requirement {
        req_id: id(1),
        doc_id: id(2),
        section_id: id(3),
        shared_with: BTreeSet::new(),
        clause_ref: clause.map(str::to_owned),
        page: PageNo::new(12).unwrap(),
        quote: NonEmptyText::new(quote).unwrap(),
        kind: RequirementKind::ReturnableDocument,
        mandatory: true,
        pass_fail: true,
        listed_as: None,
        read_before: Vec::new(),
        gate_ruling: None,
        counting_ruling: None,
        condition: None,
        weight: Weight::ONE,
        confidence: Some(Confidence::High),
        status: RequirementStatus::Assigned,
        override_reason: None,
        evidence: Vec::new(),
        superseded: None,
        extracted_at: ts("2027-01-10T09:00:00Z"),
    }
}

#[test]
fn fr_15_the_brief_is_built_from_the_requirement_and_the_rule_table() {
    let req = requirement(
        Some("4.2.1"),
        "The Contractor shall submit a certified true copy of a valid ISO 14001:2015 certificate, signed and stamped.",
    );
    let brief = missing_brief(&req);
    assert_eq!(
        brief.brief.as_str(),
        "Clause 4.2.1, page 12: The Contractor shall submit a certified true copy of a valid ISO 14001:2015 certificate, signed and stamped."
    );
    assert_eq!(brief.standard_ref.as_deref(), Some("ISO 14001:2015"));
    assert_eq!(brief.required_format.as_deref(), Some("certified true copy; signed and stamped"));
    assert_eq!(
        brief.source_hint.as_deref(),
        Some("The accredited certification body that audits the management system the standard names.")
    );
}

#[test]
fn fr_15_nothing_is_invented_when_no_rule_applies() {
    let brief = missing_brief(&requirement(None, "The Contractor shall provide a letter of comfort."));
    assert_eq!(brief.brief.as_str(), "Page 12: The Contractor shall provide a letter of comfort.");
    assert_eq!((brief.standard_ref, brief.required_format, brief.source_hint), (None, None, None));
}

#[test]
fn fr_15_several_standards_and_a_two_word_body_are_copied_as_written() {
    let brief =
        missing_brief(&requirement(Some("7.3"), "Welding to BS EN 1090 and API 1104, with inspection under ISO 9001."));
    assert_eq!(brief.standard_ref.as_deref(), Some("BS EN 1090; API 1104; ISO 9001"));
}

#[test]
fn fr_15_a_tax_clearance_brief_names_the_tax_authority() {
    let brief = missing_brief(&requirement(Some("3.1"), "Bidders shall submit a tax clearance certificate for 2024."));
    assert_eq!(
        brief.source_hint.as_deref(),
        Some("The tax authority of the jurisdiction that taxes the organisation.")
    );
    assert_eq!(brief.standard_ref, None);
}

#[test]
fn fr_105_useful_and_forgotten_documents_are_counted_once_each() {
    let rated = |req: u64, file: u64, rating: Rating| RatedMatch { req_id: id(req), file_id: FileId(id(file)), rating };
    let ratings = [
        rated(1, 10, Rating::UsefulAndForgotten),
        rated(2, 10, Rating::UsefulAndForgotten),
        rated(2, 11, Rating::UsefulAndKnown),
        rated(3, 12, Rating::NotUseful),
        rated(3, 13, Rating::UsefulAndForgotten),
    ];
    assert_eq!(useful_and_forgotten(&ratings), 2);
    assert_eq!(useful_and_forgotten(&[]), 0);
}
