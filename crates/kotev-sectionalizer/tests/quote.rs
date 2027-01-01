#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Rule C-03: a quote appears word for word on its cited page, and a candidate that fails is
//! dropped, never repaired.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use kotev_app::ports::{ParsedDocument, ParsedPage};
use kotev_domain::org::Department;
use kotev_domain::tender::PageNo;
use kotev_sectionalizer::{DropReason, appears_verbatim, draft_tender_record, extract, scan};
use kotev_testkit::fakes::SeqIds;
use kotev_testkit::fixtures::{id, sha};
use proptest::prelude::*;

const PAGE: &str = "4.2.1 The Contractor shall maintain a certified quality manage-\n\
ment system to ISO 9001:2015.\n\
Records shall be kept for a well-\n   known period of   seven\tyears\u{00A0}minimum.";

#[test]
fn c_03_any_run_of_whitespace_counts_as_one_space() {
    assert!(appears_verbatim("Records shall be kept", PAGE));
    assert!(appears_verbatim("period of seven years minimum.", PAGE));
    assert!(appears_verbatim("  period   of\nseven years  ", PAGE));
    assert!(appears_verbatim("ISO 9001:2015. Records shall", PAGE));
}

#[test]
fn c_03_a_hyphen_at_a_line_end_may_be_kept_or_dropped() {
    assert!(appears_verbatim("certified quality management system", PAGE));
    assert!(appears_verbatim("certified quality manage-ment system", PAGE));
    assert!(appears_verbatim("for a well-known period", PAGE));
    assert!(appears_verbatim("for a wellknown period", PAGE));
    assert!(appears_verbatim("environmental", "environ\u{00AD}\nmental"));
    assert!(appears_verbatim("environmental", "environ-\r\nmental"));
}

#[test]
fn c_03_a_line_end_break_is_tolerated_on_a_page_that_repeats_the_quote_words() {
    let page = "The safety manage-\nment plan covers zone 7. The safety management plan covers zone 8.";
    assert!(appears_verbatim("The safety management plan covers zone 7.", page));
    assert!(appears_verbatim("The safety manage-ment plan covers zone 7.", page));
    assert!(!appears_verbatim("The safety manage-ment plan covers zone 8.", page));
}

#[test]
fn c_03_nothing_else_is_tolerated() {
    for altered in [
        "the Contractor shall maintain",
        "The Contractor shall maintain a certified quality-management system",
        "ISO 9001:2016",
        "ISO 9001: 2015",
        "ISO9001:2015",
        "The Contractor maintain",
        "Records shall be kept,",
        "Records  shall be kept for a well known period",
    ] {
        assert!(!appears_verbatim(altered, PAGE), "{altered}");
    }
    assert!(!appears_verbatim("fire safety", "\u{FB01}re safety"));
    assert!(!appears_verbatim("\u{201C}safety\u{201D}", "\"safety\""));
}

#[test]
fn c_03_a_hyphen_before_a_blank_line_is_not_a_line_end_break() {
    assert!(!appears_verbatim("management", "manage-\n\nment"));
    assert!(!appears_verbatim("management", "manage- ment"));
}

#[test]
fn c_03_a_quote_starts_and_ends_on_a_word_boundary() {
    assert!(!appears_verbatim("ontractor shall", PAGE));
    assert!(!appears_verbatim("ISO 9001:201", PAGE));
    assert!(!appears_verbatim("manage", PAGE));
    assert!(!appears_verbatim("ment system", PAGE));
    assert!(appears_verbatim("Contractor shall", PAGE));
}

#[test]
fn c_03_an_empty_quote_never_matches() {
    assert!(!appears_verbatim("", PAGE));
    assert!(!appears_verbatim(" \n\t", PAGE));
}

fn document(pages: &[&str]) -> ParsedDocument {
    ParsedDocument {
        sha256: sha(1),
        pages: pages
            .iter()
            .zip(1..)
            .map(|(text, n)| ParsedPage {
                number: PageNo::new(n).unwrap(),
                text: (*text).to_owned(),
                heading_path: Vec::new(),
                ocr_used: false,
                ocr_confidence: None,
                page_kind: kotev_app::ports::PageKind::Native,
                blocks: Vec::new(),
            })
            .collect(),
        margins: String::new(),
        ocr_provenance: None,
    }
}

#[test]
fn c_03_a_candidate_whose_quote_is_not_on_its_page_is_dropped_not_repaired() {
    let doc = document(&[
        "4.1 The Contractor shall hold ISO 14001 certification.\n\n4.2 The Contractor shall hold ISO 45001 certification.",
    ]);
    let mut found = scan(&doc);
    assert_eq!(found.candidates.len(), 2);
    found.candidates[0].quote = "The Contractor shall hold ISO 14000 certification.".to_owned();
    let sections = BTreeMap::from([(Department::Hse, id(60))]);

    let extraction = extract(id(70), &doc, &found, &sections, None, &SeqIds::from(9_000)).unwrap();

    let kept: Vec<&str> = extraction.event.requirements.iter().map(|r| r.quote.as_str()).collect();
    assert_eq!(kept, ["The Contractor shall hold ISO 45001 certification."]);
    assert_eq!(extraction.dropped.len(), 1);
    assert_eq!(extraction.dropped[0].reason, DropReason::QuoteNotOnPage);
    assert_eq!(extraction.dropped[0].quote, "The Contractor shall hold ISO 14000 certification.");
}

#[test]
fn c_03_a_candidate_that_cites_the_wrong_page_is_dropped() {
    let doc = document(&["4.1 The Contractor shall hold ISO 14001 certification.", "Annex A"]);
    let mut found = scan(&doc);
    found.candidates[0].page = PageNo::new(2).unwrap();
    let mut missing = found.candidates[0].clone();
    missing.page = PageNo::new(7).unwrap();
    found.candidates.push(missing);
    let sections = BTreeMap::from([(Department::Hse, id(60))]);

    let extraction = extract(id(70), &doc, &found, &sections, None, &SeqIds::from(9_000)).unwrap();

    assert_eq!(extraction.event.requirements, Vec::new());
    let reasons: Vec<DropReason> = extraction.dropped.iter().map(|d| d.reason).collect();
    assert_eq!(reasons, [DropReason::QuoteNotOnPage, DropReason::PageMissing]);
}

/// A `.docx` without page breaks reaches the sectionaliser as one page, so a long tender is one
/// long page. Checking each quote against it must not cost the length of the page again.
#[test]
fn c_03_quotes_on_one_long_page_are_checked_in_time_linear_in_the_page() {
    let clauses = (0..8_000).fold(String::new(), |mut page, n| {
        let (section, clause) = (n / 50 + 1, n % 50 + 1);
        let _ = write!(
            page,
            "{section}.{clause} The Contractor shall deliver item number {n} to the store on or before the due date \
             stated.\n\n"
        );
        page
    });
    let doc = document(&[&clauses]);
    let sections = BTreeMap::from([(Department::Hse, id(60))]);
    let started = std::time::Instant::now();
    let extraction = extract(id(70), &doc, &scan(&doc), &sections, None, &SeqIds::from(9_000)).unwrap();
    let record = draft_tender_record(&doc);
    let took = started.elapsed();
    assert_eq!((extraction.event.requirements.len(), extraction.dropped.len()), (8_000, 0));
    assert_eq!(record.deadlines.len(), 0, "no clause states a date or a time");
    // In a debug build the linear work takes about six seconds, two each for the scan, the
    // extraction and the record. Checking each quote against the whole page took over 13 minutes.
    assert!(took < std::time::Duration::from_secs(60), "{took:?}");
}

proptest! {
    #[test]
    fn c_03_any_run_of_whole_words_verifies_whatever_the_page_spacing(
        page_words in prop::collection::vec("[A-Za-z0-9]{1,8}", 3..40),
        separators in prop::collection::vec(prop::sample::select(vec![" ", "\n", "  ", "\t", " \r\n ", "\u{00A0}"]), 40),
        start in 0usize..40,
        len in 1usize..12,
    ) {
        let page: String = page_words.iter().zip(&separators).flat_map(|(w, s)| [w.as_str(), *s]).collect();
        let start = start % page_words.len();
        let end = (start + len).min(page_words.len());
        let quote = page_words[start..end].join(" ");
        prop_assert!(appears_verbatim(&quote, &page));
    }

    #[test]
    fn c_03_a_run_of_words_verifies_with_each_line_end_break_kept_or_dropped(
        // Few letters, so words repeat and a quote's rarest word is often not its first.
        page_words in prop::collection::vec(("[a-c]{2,3}", "[a-c]{2,3}", any::<bool>(), any::<bool>()), 3..30),
        start in 0usize..30,
        len in 1usize..10,
    ) {
        // A word whose first flag is set is broken across a line end on the page. The quote writes
        // it with its hyphen when the second flag is set, joined otherwise.
        let page = page_words
            .iter()
            .map(|(head, tail, broken, _)| if *broken { format!("{head}-\n{tail} ") } else { format!("{head}{tail} ") })
            .collect::<Vec<_>>()
            .concat();
        let start = start % page_words.len();
        let end = (start + len).min(page_words.len());
        let quote: Vec<String> = page_words[start..end]
            .iter()
            .map(|(head, tail, broken, keep)| if *broken && *keep { format!("{head}-{tail}") } else { format!("{head}{tail}") })
            .collect();
        prop_assert!(appears_verbatim(&quote.join(" "), &page), "{:?} on {:?}", quote, page);
    }
}
