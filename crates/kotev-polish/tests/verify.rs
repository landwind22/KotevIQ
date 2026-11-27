#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The verify step of Final Polish (FR-34, FR-92, UC-08 step 4) and the facts it reads.

use kotev_domain::policy::{DatedFact, FreshnessLimits, OrgPolicy};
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
    let policy = limit(DatedFact::Prices, u32::MAX);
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

/// A limit of `days` for one kind of dated fact, and no practical limit for the others.
fn limit(fact: DatedFact, days: u32) -> OrgPolicy {
    let pick = |kind: DatedFact| if kind == fact { days } else { u32::MAX };
    let freshness_days = FreshnessLimits {
        prices: pick(DatedFact::Prices),
        headcount: pick(DatedFact::Headcount),
        certificates: pick(DatedFact::Certificates),
        project_values: pick(DatedFact::ProjectValues),
    };
    OrgPolicy { freshness_days, ..OrgPolicy::default() }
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
    assert!(
        !check("Our day rate is USD 4,500.", &[old], "", &OrgPolicy::default()).checks.freshness,
        "the default limit for prices is 90 days"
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

const YARD: &str = "Our quality manual was revised in 2023. We shipped 400 tonnes of line pipe to the Bonny yard.";

fn yard() -> Cited<'static> {
    cited(YARD, "2026-06-01")
}

#[test]
fn fr_34_a_body_or_client_named_in_no_cited_source_fails_coverage() {
    let verdict = check(
        "We are registered with the Petroleum Technology Development Fund and hold a framework with Seplat Energy Plc.",
        &[yard()],
        "",
        &OrgPolicy::default(),
    );
    assert!(!verdict.checks.coverage);
    for name in ["Petroleum Technology Development Fund", "Seplat Energy Plc"] {
        assert!(
            verdict.findings.contains(&Finding::NotInSource { fact: name.into() }),
            "{name}: {:?}",
            verdict.findings
        );
    }
    assert_eq!(check("The pipe went to the BONNY yard.", &[yard()], "", &OrgPolicy::default()).checks, PASSED);
}

#[test]
fn fr_34_a_claim_whose_key_words_are_in_no_cited_source_fails_coverage() {
    let alone =
        check("We maintain an unbroken record of zero recordable injuries.", &[yard()], "", &OrgPolicy::default());
    assert_eq!(
        alone.findings,
        [Finding::NotInSource { fact: "We maintain an unbroken record of zero recordable injuries".into() }]
    );
    let mixed = check(
        "We shipped 400 tonnes of line pipe to the Bonny yard and maintain zero recordable injuries.",
        &[yard()],
        "",
        &OrgPolicy::default(),
    );
    assert_eq!(mixed.findings, [Finding::NotInSource { fact: "maintain zero recordable injuries".into() }]);
}

#[test]
fn fr_34_a_figure_keeps_its_multiplier() {
    let inflated = check("We shipped 400 thousand tonnes of line pipe.", &[yard()], "", &OrgPolicy::default());
    assert_eq!(inflated.findings, [Finding::NotInSource { fact: "400 thousand".into() }]);
    let glued = check("We shipped 400k tonnes of line pipe.", &[yard()], "", &OrgPolicy::default());
    assert_eq!(glued.findings, [Finding::NotInSource { fact: "400k".into() }]);

    let hours = cited("The crews worked 1.5 million man-hours without a lost-time injury.", "2026-06-01");
    for same in ["The crews worked 1,500,000 man-hours.", "The crews worked 1.5 million man-hours."] {
        assert_eq!(check(same, &[hours], "", &OrgPolicy::default()).checks, PASSED, "{same}");
    }
    let shrunk = check("The crews worked 1.5 man-hours.", &[hours], "", &OrgPolicy::default());
    assert_eq!(shrunk.findings, [Finding::NotInSource { fact: "1.5".into() }]);
}

#[test]
fn fr_34_a_figure_is_supported_only_where_the_source_counts_the_same_thing() {
    let year_as_count = check("We have 2023 welders on our books.", &[yard()], "", &OrgPolicy::default());
    assert!(
        year_as_count.findings.contains(&Finding::NotInSource { fact: "2023".into() }),
        "{:?}",
        year_as_count.findings
    );
    let tonnes_as_count = check("We shipped 400 welders to the Bonny yard.", &[yard()], "", &OrgPolicy::default());
    assert!(tonnes_as_count.findings.contains(&Finding::NotInSource { fact: "400".into() }));
    assert_eq!(check("We shipped 400 tonnes to the Bonny yard.", &[yard()], "", &OrgPolicy::default()).checks, PASSED);
    assert_eq!(check("The quality manual was revised in 2023.", &[yard()], "", &OrgPolicy::default()).checks, PASSED);
}

#[test]
fn fr_34_a_faithful_quote_or_close_paraphrase_still_passes() {
    let record = "Delta Pipeline Services completed 42 km of 24-inch gas pipeline for the Okpai Phase II project \
                  in 2024, with zero lost-time incidents across 1.2 million man-hours.";
    let source = cited(record, "2026-06-01");
    for faithful in [
        record,
        "We completed the Okpai Phase II project in 2024, laying 42 km of 24-inch gas pipeline.",
        "Across 1,200,000 man-hours on Okpai Phase II, we recorded zero lost-time incidents.",
        "DELTA PIPELINE SERVICES delivered 42 km of 24-inch pipeline with zero lost-time incidents.",
        "The completion of the 24-inch Okpai pipeline by Delta Pipeline Services came in 2024.",
    ] {
        let verdict = check(faithful, &[source], "", &OrgPolicy::default());
        assert_eq!(verdict.checks, PASSED, "{faithful}: {:?}", verdict.findings);
    }
}

#[test]
fn fr_34_another_clients_name_is_caught_whatever_its_spacing_hyphens_accents_or_legal_suffix() {
    let clients = ["PetroNova".to_owned(), "Groupe Électrique Lyonnais".to_owned(), "Kestrel Marine Ltd".to_owned()];
    let source = cited("We laid 42 km of pipeline.", "2026-06-01");
    let named = |text: &str| {
        verify(text, &[source], "", &clients, &OrgPolicy::default(), date(TODAY))
            .findings
            .into_iter()
            .filter_map(|f| match f {
                Finding::NamesOtherClient { name } => Some(name),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (text, client) in [
        ("We laid 42 km of pipeline for Petro Nova.", "PetroNova"),
        ("We laid 42 km of pipeline for Petro-Nova.", "PetroNova"),
        ("We laid 42 km of pipeline for PETRONOVA's terminal.", "PetroNova"),
        ("We laid 42 km of pipeline for Groupe Electrique Lyonnais.", "Groupe Électrique Lyonnais"),
        ("We laid 42 km of pipeline for GROUPE ÉLECTRIQUE-LYONNAIS.", "Groupe Électrique Lyonnais"),
        ("We laid 42 km of pipeline for Kestrel Marine Limited.", "Kestrel Marine Ltd"),
        ("We laid 42 km of pipeline for Kestrel Marine.", "Kestrel Marine Ltd"),
    ] {
        assert_eq!(named(text), [client], "{text}");
    }
    for clean in ["We laid 42 km of pipeline for Nova.", "We laid 42 km of petrol pipeline.", "Kestrel Lyonnais"] {
        assert_eq!(named(clean), Vec::<String>::new(), "{clean}");
    }
}

#[test]
fn fr_92_by_default_a_dated_fact_from_an_old_or_undated_source_is_stale() {
    let text = "Our day rate is USD 1,200. We hold ISO 9001 certification.";
    let suggestion = "Our day rate is USD 1,200 and we hold ISO 9001 certification.";
    for source in [Cited { text, doc_date: None }, cited(text, "2016-03-01")] {
        let verdict = check(suggestion, &[source], "", &OrgPolicy::default());
        assert!(!verdict.checks.freshness, "{source:?}");
        assert!(verdict.findings.contains(&Finding::Stale { fact: "USD 1,200".into(), kind: DatedFact::Prices }));
        assert!(verdict.findings.contains(&Finding::Stale { fact: "ISO 9001".into(), kind: DatedFact::Certificates }));
    }
    assert_eq!(check(suggestion, &[cited(text, "2026-12-20")], "", &OrgPolicy::default()).checks, PASSED);
}
