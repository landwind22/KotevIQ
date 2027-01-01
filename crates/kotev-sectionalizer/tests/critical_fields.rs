#![expect(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use std::collections::BTreeMap;

use kotev_app::ports::{PageKind, ParsedDocument, ParsedPage};
use kotev_domain::org::Department;
use kotev_domain::tender::{Confidence, DocKind, PageNo};
use kotev_sectionalizer::{CriticalFieldKind, ReviewReason, classify, detect_critical_fields, extract, scan};
use kotev_testkit::World;
use kotev_testkit::fakes::SeqIds;
use kotev_testkit::fixtures::sha;

fn slice_chars(text: &str, start: u32, end: u32) -> String {
    let s = usize::try_from(start).unwrap();
    let e = usize::try_from(end).unwrap();
    text.chars().skip(s).take(e - s).collect()
}

fn doc_with_page(text: &str, ocr_used: bool, ocr_confidence: Option<u8>) -> ParsedDocument {
    ParsedDocument {
        sha256: sha(1),
        pages: vec![ParsedPage {
            number: PageNo::MIN,
            text: text.to_owned(),
            heading_path: Vec::new(),
            ocr_used,
            ocr_confidence,
            page_kind: if ocr_used { PageKind::Scan } else { PageKind::Native },
            blocks: Vec::new(),
        }],
        margins: String::new(),
        ocr_provenance: None,
    }
}

#[test]
fn detects_clean_epc_codes_without_false_lookalike_flags() {
    let text = "Comply with ISO 45001, ISO 9001:2015, API 5L-X65, ASME B16.5, 316L, and DN300 piping.";
    let fields = detect_critical_fields(text);
    for expected in ["ISO 45001", "ISO 9001:2015", "API 5L-X65", "ASME B16.5", "316L", "DN300"] {
        let hit =
            fields.iter().find(|f| f.value == expected).unwrap_or_else(|| panic!("missing {expected} in {fields:?}"));
        assert_eq!(hit.kind, CriticalFieldKind::PartOrStandardCode, "{expected}");
        assert!(!hit.lookalike, "clean code {expected} must not be flagged");
        assert_eq!(slice_chars(text, hit.char_start, hit.char_end), expected);
    }
    let hse_formulas = detect_critical_fields("Monitor CO2, H2O, SO2, NO2, N2O, NH3, CH4, PM10, and H2S limits.");
    assert!(
        hse_formulas.iter().all(|f| !f.lookalike),
        "chemical/HSE formulas must not trigger look-alike flags: {hse_formulas:?}"
    );
    assert!(hse_formulas.is_empty(), "chemical/HSE formulas must not be emitted as part codes: {hse_formulas:?}");
    let embedded_date = detect_critical_fields("1-2027-03-15");
    assert!(embedded_date.iter().any(|f| f.kind == CriticalFieldKind::DateOrDeadline && f.value == "2027-03-15"));
    let hyphen_corrupt = detect_critical_fields("Comply with A5ME-B16.");
    assert!(
        hyphen_corrupt
            .iter()
            .any(|f| f.kind == CriticalFieldKind::PartOrStandardCode && f.value == "A5ME-B16" && f.lookalike)
    );
}

#[test]
fn detects_ocr_lookalike_codes_amounts_quantities_and_dates_with_exact_offsets() {
    let text = "Réf IS0 9001, 1SO 45001, ISO 45OO1, PT-O451, LOT-I2, DN1OO, USD 5,OOO, 1O%, 1OO mm, 25/O3/2027.";
    let fields = detect_critical_fields(text);
    let expected = [
        ("IS0 9001", CriticalFieldKind::PartOrStandardCode),
        ("1SO 45001", CriticalFieldKind::PartOrStandardCode),
        ("ISO 45OO1", CriticalFieldKind::PartOrStandardCode),
        ("PT-O451", CriticalFieldKind::PartOrStandardCode),
        ("LOT-I2", CriticalFieldKind::PartOrStandardCode),
        ("DN1OO", CriticalFieldKind::PartOrStandardCode),
        ("USD 5,OOO", CriticalFieldKind::MonetaryOrPercentage),
        ("1O%", CriticalFieldKind::MonetaryOrPercentage),
        ("1OO mm", CriticalFieldKind::QuantityOrUnit),
        ("25/O3/2027", CriticalFieldKind::DateOrDeadline),
    ];
    for (value, kind) in expected {
        let hit = fields.iter().find(|f| f.value == value).unwrap_or_else(|| panic!("missing {value} in {fields:?}"));
        assert_eq!(hit.kind, kind, "{value}");
        assert!(hit.lookalike, "{value} should be flagged as look-alike");
        assert_eq!(slice_chars(text, hit.char_start, hit.char_end), value);
    }
}

#[test]
fn classify_and_extract_flag_low_ocr_confidence_and_lookalikes() {
    let clean = "The Contractor shall hold a valid ISO 45001 certificate.";
    let high_ocr_scan = scan(&doc_with_page(clean, true, Some(92)));
    let high_cls = classify(&high_ocr_scan.candidates[0], None);
    assert_eq!(high_cls.confidence, Confidence::Medium);
    assert!(high_cls.review.contains(&ReviewReason::OcrText));
    assert!(!high_cls.review.contains(&ReviewReason::LowOcrConfidence));
    assert!(!high_cls.review.contains(&ReviewReason::CriticalFieldLookalike));

    let low_ocr_scan = scan(&doc_with_page(clean, true, Some(78)));
    let low_cls = classify(&low_ocr_scan.candidates[0], None);
    assert_eq!(low_cls.confidence, Confidence::Low);
    assert!(low_cls.review.contains(&ReviewReason::LowOcrConfidence));

    let lookalike_text = "4.1 The Contractor shall meet IS0 45OO1 and provide a bid bond of USD 5,OOO.";
    let doc = doc_with_page(lookalike_text, true, Some(74));
    let mut world = World::new();
    world.create_tender();
    let doc_id = world.add_document(DocKind::Main, 1);
    let sections = BTreeMap::from([(Department::Hse, world.hse_section), (Department::Finance, world.finance_section)]);
    let extraction = extract(doc_id, &doc, &scan(&doc), &sections, None, &SeqIds::from(600_000)).unwrap();
    let req_id = extraction.event.requirements[0].req_id;
    assert!(extraction.review[&req_id].contains(&ReviewReason::OcrText));
    assert!(extraction.review[&req_id].contains(&ReviewReason::LowOcrConfidence));
    assert!(extraction.review[&req_id].contains(&ReviewReason::CriticalFieldLookalike));
    assert!(extraction.critical_fields[&req_id].iter().any(|f| f.value == "IS0 45OO1" && f.lookalike));
    assert!(extraction.critical_fields[&req_id].iter().any(|f| f.value == "USD 5,OOO" && f.lookalike));

    for reason in [
        ReviewReason::ModelUnsure,
        ReviewReason::ModelError,
        ReviewReason::OffSchema,
        ReviewReason::MandatoryDisagrees,
        ReviewReason::DisqualifierMissed,
        ReviewReason::PassFailNotMandatory,
        ReviewReason::ConditionNotInQuote,
        ReviewReason::DepartmentDisagrees,
        ReviewReason::NoKeywordMatch,
        ReviewReason::AmbiguousKeywords,
        ReviewReason::SuspectedInjection,
        ReviewReason::OcrText,
        ReviewReason::NoSectionForDepartment,
        ReviewReason::LowOcrConfidence,
        ReviewReason::CriticalFieldLookalike,
    ] {
        assert_eq!(ReviewReason::parse(reason.as_str()), Some(reason));
    }
}

#[test]
fn detects_part_code_after_lowercase_prefix_and_handles_adversarial_inputs_in_linear_time() {
    let prefixed = "foo-PT-O451";
    let hits = detect_critical_fields(prefixed);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].value, "PT-O451");
    assert_eq!(hits[0].kind, CriticalFieldKind::PartOrStandardCode);
    assert!(hits[0].lookalike);
    assert_eq!(slice_chars(prefixed, hits[0].char_start, hits[0].char_end), "PT-O451");

    let cases = [
        "1-".repeat(10_000),
        "1,".repeat(10_000),
        "ISO-".repeat(5_000),
        format!("{}-a-A", "1-".repeat(9_998)),
        format!("{}A", "1.".repeat(10_000)),
    ];
    let started = std::time::Instant::now();
    for case in &cases {
        assert!(detect_critical_fields(case).is_empty(), "unexpected hit in adversarial input of len {}", case.len());
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "adversarial critical-field scan took {:?}",
        started.elapsed()
    );
}
