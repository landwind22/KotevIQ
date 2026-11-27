#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The verify step of Final Polish (FR-34, FR-92, UC-08 step 4) and the facts it reads.

use std::collections::BTreeMap;

use kotev_domain::policy::{DatedFact, OrgPolicy};
use kotev_domain::suggestion::Checks;
use kotev_polish::{Cited, FactKey, Finding, Verdict, facts, verify};
use kotev_testkit::fixtures::date;

const TODAY: &str = "2027-01-10";
const PASSED: Checks = Checks { freshness: true, confidentiality: true, consistency: true, coverage: true };

fn cited<'a>(text: &'a str, doc_date: &str) -> Cited<'a> {
    Cited { text, doc_date: Some(date(doc_date)) }
}

fn check(suggestion: &str, sources: &[Cited<'_>], draft: &str, policy: &OrgPolicy) -> Verdict {
    verify(suggestion, sources, draft, &["Acme Oil".to_owned(), "Northwind Gas Ltd".to_owned()], policy, date(TODAY))
}

fn keys(text: &str) -> Vec<FactKey> {
    facts(text).into_iter().map(|f| f.key).collect()
}

#[test]
fn facts_have_one_canonical_form() {
    assert_eq!(keys("USD 1.2 million"), keys("USD 1,200,000"));
    assert_eq!(keys("$1.2m"), keys("US$ 1,200,000"));
    assert_eq!(keys("₦45,000"), keys("45,000 naira"));
    assert_eq!(keys("15%"), keys("15 per cent"));
    assert_eq!(keys("10 March 2027"), keys("March 10, 2027"));
    assert_eq!(keys("10th of March 2027"), keys("2027-03-10"));
    assert_eq!(keys("25/03/2027"), keys("25 March 2027"));
    assert_ne!(keys("USD 1,200,000"), keys("EUR 1,200,000"));
    assert_eq!(
        keys("ISO 9001:2015"),
        [FactKey::Standard { body: "ISO".into(), id: "9001".into(), year: Some("2015".into()) }]
    );
    assert_eq!(keys("ASME B31.3."), [FactKey::Standard { body: "ASME".into(), id: "B31.3".into(), year: None }]);
    assert_eq!(keys("BS EN 1090"), [FactKey::Standard { body: "BS EN".into(), id: "1090".into(), year: None }]);
    assert_eq!(keys("03/04/2027"), [FactKey::NumericDate("03/04/2027".into())]);
    assert_eq!(keys("clause 4.2.1"), [FactKey::Code("4.2.1".into())]);
}

#[test]
fn a_figure_is_labelled_by_the_word_that_says_what_it_counts() {
    let labels: Vec<Option<String>> =
        facts("a workforce of 250 staff, 15 years of experience, contract value of USD 2 million. In 2019 we began.")
            .into_iter()
            .map(|f| f.label)
            .collect();
    assert_eq!(labels, [Some("staff".into()), Some("year".into()), Some("value".into()), None]);
}

#[test]
fn fr_34_a_suggestion_whose_figure_is_not_in_its_source_fails_coverage() {
    let source = cited("Delta completed 42 km of 24-inch pipeline for the Okpai project in 2024.", "2026-06-01");
    let verdict = check("We completed 48 km of 24-inch pipeline in 2024.", &[source], "", &OrgPolicy::default());
    assert_eq!(verdict.checks, Checks { coverage: false, ..PASSED });
    assert_eq!(verdict.findings, [Finding::NotInSource { fact: "48".into() }]);

    let verdict = check("We completed 42 km of 24-inch pipeline in 2024.", &[source], "", &OrgPolicy::default());
    assert_eq!(verdict.checks, PASSED);
}

#[test]
fn fr_34_every_kind_of_fact_must_come_from_a_cited_source() {
    let source = cited(
        "Certified to ISO 9001:2015 on 10 March 2024. Lost time injury rate 0.12%. Contract value USD 1,200,000.",
        "2026-06-01",
    );
    let policy = OrgPolicy::default();
    for supported in ["ISO 9001", "ISO 9001:2015", "March 2024", "0.12%", "USD 1.2 million", "since 2024"] {
        assert_eq!(check(supported, &[source], "", &policy).checks, PASSED, "{supported}");
    }
    for unsupported in ["ISO 14001", "ISO 9001:2008", "11 March 2024", "0.21%", "EUR 1.2 million", "since 2023"] {
        assert!(!check(unsupported, &[source], "", &policy).checks.coverage, "{unsupported}");
    }
}

#[test]
fn c_09_with_no_cited_source_coverage_fails_even_without_figures() {
    let verdict = check("We are committed to safety.", &[], "", &OrgPolicy::default());
    assert!(!verdict.checks.coverage);
    assert_eq!(verdict.findings, [Finding::NoSource]);
}

#[test]
fn uc_08_a_suggestion_that_names_another_client_fails_confidentiality() {
    let source = cited("We laid 42 km of pipeline for Acme Oil.", "2026-06-01");
    let verdict = check("We laid 42 km of pipeline for ACME OIL.", &[source], "", &OrgPolicy::default());
    assert_eq!(verdict.checks, Checks { confidentiality: false, ..PASSED });
    assert_eq!(verdict.findings, [Finding::NamesOtherClient { name: "Acme Oil".into() }]);
    let partial = check("We laid 42 km of pipeline for Acme.", &[source], "", &OrgPolicy::default());
    assert!(partial.checks.confidentiality, "a name matches only as a whole");
}

#[test]
fn uc_08_an_email_address_is_personal_data() {
    let source = cited("Contact the HSE manager.", "2026-06-01");
    let verdict = check("Contact our HSE manager at j.okafor@dps.example.", &[source], "", &OrgPolicy::default());
    assert_eq!(verdict.findings, [Finding::PersonalData]);
    assert!(check("Contact our HSE manager @ site.", &[source], "", &OrgPolicy::default()).checks.confidentiality);
}

fn limit(fact: DatedFact, days: u32) -> OrgPolicy {
    OrgPolicy { freshness_days: BTreeMap::from([(fact, days)]), ..OrgPolicy::default() }
}

#[test]
fn fr_92_a_stale_price_fails_freshness() {
    let old = cited("Day rate for a welding crew: USD 4,500.", "2025-01-15");
    let verdict = check("Our day rate for a welding crew is USD 4,500.", &[old], "", &limit(DatedFact::Prices, 180));
    assert_eq!(verdict.checks, Checks { freshness: false, ..PASSED });
    assert_eq!(verdict.findings, [Finding::Stale { fact: "USD 4,500".into(), kind: DatedFact::Prices }]);
    assert_eq!(verdict.stale_sources, [true]);

    let fresh = cited("Day rate for a welding crew: USD 4,500.", "2026-12-01");
    assert_eq!(check("Our day rate is USD 4,500.", &[fresh], "", &limit(DatedFact::Prices, 180)).checks, PASSED);
    assert_eq!(
        check("Our day rate is USD 4,500.", &[old], "", &OrgPolicy::default()).checks,
        PASSED,
        "no limit, nothing stale"
    );
}

#[test]
fn fr_92_one_fresh_covering_source_is_enough_and_an_undated_one_is_stale() {
    let old = cited("Contract value USD 2 million.", "2020-01-01");
    let fresh = cited("Contract value USD 2 million, confirmed.", "2026-11-01");
    let policy = limit(DatedFact::ProjectValues, 365);
    let verdict = check("A contract value of USD 2 million.", &[old, fresh], "", &policy);
    assert_eq!(verdict.checks, PASSED);
    assert_eq!(verdict.stale_sources, [true, false]);
    let undated = Cited { text: "Contract value USD 2 million.", doc_date: None };
    assert!(!check("A contract value of USD 2 million.", &[undated], "", &policy).checks.freshness);
}

#[test]
fn fr_92_headcount_and_certificates_have_their_own_limits() {
    let source = cited("A workforce of 250 staff, certified to ISO 45001.", "2025-06-01");
    let headcount = check("A workforce of 250 staff.", &[source], "", &limit(DatedFact::Headcount, 90));
    assert_eq!(headcount.findings, [Finding::Stale { fact: "250".into(), kind: DatedFact::Headcount }]);
    let certificate = check("Certified to ISO 45001.", &[source], "", &limit(DatedFact::Certificates, 90));
    assert!(!certificate.checks.freshness);
    assert_eq!(check("250 staff and ISO 45001.", &[source], "", &limit(DatedFact::Prices, 1)).checks, PASSED);
}

#[test]
fn uc_08_a_figure_that_contradicts_the_draft_fails_consistency() {
    let source = cited("A workforce of 250 staff and 15 years of experience.", "2026-06-01");
    let draft = "Section 2. Our team: 300 staff across three sites. We have 15 years of experience.";
    let verdict = check("We field 250 staff.", &[source], draft, &OrgPolicy::default());
    assert_eq!(verdict.checks, Checks { consistency: false, ..PASSED });
    assert_eq!(verdict.findings, [Finding::ConflictsWithDraft { fact: "250".into() }]);
    assert_eq!(check("With 15 years of experience.", &[source], draft, &OrgPolicy::default()).checks, PASSED);
}

#[test]
fn uc_08_a_figure_agrees_when_the_draft_states_it_among_others() {
    let source = cited("We delivered 3 projects in Lagos.", "2026-06-01");
    let draft = "We delivered 3 projects in Lagos and 5 projects in Abuja.";
    assert_eq!(check("We delivered 3 projects.", &[source], draft, &OrgPolicy::default()).checks, PASSED);
    let unlabelled = check(
        "In 2021, we started.",
        &[cited("In 2021, we started.", "2026-06-01")],
        "In 2019, we began.",
        &OrgPolicy::default(),
    );
    assert_eq!(unlabelled.checks, PASSED, "figures with no label are not compared");
}
