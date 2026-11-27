#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The runner on a three-clause tender: extraction, an addendum that deletes a clause, evidence
//! attached through the domain, and answers read from tender state.

use std::collections::BTreeMap;

use kotev_eval::golden::{GoldenTender, Problem, parse};
use kotev_eval::run::run_tender;
use kotev_eval::score::{Status, Target, score};

const ITT_1: &str = "\
4.1 The Contractor shall submit a valid ISO 45001 certi-
fication for its management system.

4.2 Tenderers should describe their training programme.";

const ITT_2: &str = "4.3 Bids without a bid bond will be rejected.";

const ADDENDUM: &str = "Clause 4.2 is deleted.";

/// Clause 4.2 is deleted by the addendum, so the reference list leaves it out. The ISO 45001
/// evidence expires before the questions are asked; the bid bond evidence does not.
const GOLDEN: &str = r#"[tender]
synthetic = true
smoke = true
received_on = 2027-01-11
asked_on = 2027-02-15

[[document]]
id = "itt"
kind = "main"

[[document]]
id = "add-1"
kind = "addendum"
amends = "itt"
scope = "partial"

[[requirement]]
id = "R1"
document = "itt"
page = 1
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

fn golden(source: &str) -> GoldenTender {
    let pages = BTreeMap::from([("itt", vec![ITT_1, ITT_2]), ("add-1", vec![ADDENDUM])]);
    let read = |id: &str| -> Result<Vec<String>, (String, Problem)> {
        Ok(pages[id].iter().map(|p| (*p).to_owned()).collect())
    };
    parse("t-run", source, &read).unwrap()
}

#[test]
fn blind_protocol_a_small_tender_runs_through_the_sectionaliser_and_the_domain() {
    let golden = golden(GOLDEN);
    let observed = run_tender(&golden, None).unwrap();
    let statuses: Vec<Status> = observed.answers.iter().map(|a| a.status).collect();
    assert_eq!(statuses, [Status::NotMet, Status::Met, Status::NotFound]);
    let scored = score(&golden, &observed);
    assert_eq!(scored.failed, Vec::<Target>::new());
    assert_eq!((scored.scores.recall.part, scored.scores.recall.whole), (2, 2));
    assert_eq!(
        (scored.scores.precision.part, scored.scores.precision.whole),
        (2, 2),
        "the clause the addendum deletes is no longer live"
    );
}

#[test]
fn t_03_met_is_earned_only_by_evidence_attached_through_the_domain() {
    let unbacked = GOLDEN
        .replace("[[evidence]]\nrequirement = \"R2\"\nclaim = \"met\"\n", "")
        .replace("requirement = \"R2\"\nexpect = \"met\"", "requirement = \"R2\"\nexpect = \"not_met\"");
    let observed = run_tender(&golden(&unbacked), None).unwrap();
    assert_eq!(observed.answers[1].status, Status::NotMet);
}
