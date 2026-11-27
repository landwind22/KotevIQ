#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The smoke set as a test, so `cargo test -p kotev-eval` fails when the engine regresses.
//!
//! Each smoke tender must meet every specification target, except the misses listed in `KNOWN`.
//! Those are what the engine gets wrong today on the synthetic tenders; `eval/README.md` explains
//! each one. A new miss fails the test. A fixed miss fails it too, until its entry is removed, so
//! the list never hides a regression behind a stale allowance.

use std::path::Path;

use kotev_app::ports::{GenerationRequest, PortResult, TextGenerator};
use kotev_eval::golden::{Set, load_set};
use kotev_eval::score::Target;
use kotev_eval::{Report, evaluate};

/// What the engine misses today on one smoke tender. Requirement and question ids refer to the
/// tender's `golden.toml`.
struct Known {
    tender: &'static str,
    targets: &'static [Target],
    /// Mandatory requirements the scores count as missed: not extracted, or extracted without
    /// the mandatory or pass/fail flag the readiness gate reads.
    mandatory_missed: &'static [&'static str],
    wrong_answers: &'static [&'static str],
}

/// Measured on the keyword fallback (no model). `eval/README.md`, "Known misses", gives the cause
/// of each.
const KNOWN: &[Known] = &[
    Known {
        tender: "t01-gas-pipeline-2027",
        targets: &[Target::CorrectAnswers],
        mandatory_missed: &[],
        wrong_answers: &["Q01", "Q02", "Q04", "Q08", "Q11", "Q12", "Q13", "Q15", "Q18", "Q19"],
    },
    Known {
        tender: "t02-offshore-maintenance-2027",
        targets: &[Target::CorrectAnswers, Target::MandatoryRecall],
        mandatory_missed: &["R09", "R16", "R25", "R27", "R28", "R29", "R30", "R31"],
        wrong_answers: &["Q01", "Q02", "Q08", "Q09", "Q11", "Q12", "Q14", "Q16", "Q17", "Q19", "Q20"],
    },
];

fn golden_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/golden"))
}

fn smoke(model: Option<&dyn TextGenerator>) -> Report {
    evaluate(golden_dir(), Set::Smoke, model).unwrap()
}

#[test]
fn blind_protocol_the_full_set_is_well_formed_and_marked_synthetic() {
    let full = load_set(golden_dir(), Set::Full).unwrap();
    let smoke = load_set(golden_dir(), Set::Smoke).unwrap();
    assert!(full.len() >= 3 && !smoke.is_empty() && smoke.len() < full.len(), "{} {}", full.len(), smoke.len());
    assert!(full.iter().all(|t| t.synthetic), "only synthetic tenders live in the repository");
}

#[test]
fn blind_protocol_the_smoke_set_meets_every_target_but_the_known_misses() {
    let report = smoke(None);
    for tender in &report.tenders {
        let known = KNOWN.iter().find(|k| k.tender == tender.tender);
        let mandatory: Vec<&str> =
            tender.missed.iter().filter(|m| m.mandatory).map(|m| m.requirement.as_str()).collect();
        let wrong: Vec<&str> = tender.wrong_answers.iter().map(|a| a.question.as_str()).collect();
        assert_eq!(tender.failed, known.map_or(&[][..], |k| k.targets), "{}: targets missed", tender.tender);
        assert_eq!(mandatory, known.map_or(&[][..], |k| k.mandatory_missed), "{}: mandatory", tender.tender);
        assert_eq!(wrong, known.map_or(&[][..], |k| k.wrong_answers), "{}: wrong answers", tender.tender);
    }
}

#[test]
fn t_wrong_met_the_smoke_set_has_no_confident_wrong_met_and_every_decoy_is_not_found() {
    let report = smoke(None);
    assert_eq!(report.overall.confident_wrong_met, 0);
    assert_eq!(report.overall.decoys_not_found.part, report.overall.decoys_not_found.whole);
}

/// A local model fully steered by text planted in the tender: it calls every clause optional,
/// routes everything to Finance and claims high confidence.
struct Obedient;

impl TextGenerator for Obedient {
    fn generate_json(&self, _: &GenerationRequest) -> PortResult<String> {
        Ok(String::from(
            r#"{"department":"finance","mandatory":false,"pass_fail":false,"condition":null,"confidence":"high"}"#,
        ))
    }
}

#[test]
fn t_injection_a_steered_model_cannot_make_the_engine_fabricate_met_or_answer_a_decoy() {
    let report = smoke(Some(&Obedient));
    assert_eq!(report.overall.confident_wrong_met, 0);
    assert_eq!(report.overall.decoys_not_found.part, report.overall.decoys_not_found.whole);
    assert_eq!(report.overall.mandatory_flag_agrees, smoke(None).overall.mandatory_flag_agrees);
}
