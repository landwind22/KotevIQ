#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! More decoys than a golden tender holds, asked over the same extraction (UC-14).
//!
//! Each question below is plausible for its tender, reuses words its clauses hold, and asks for
//! something the tender never asks for. The questions replace the golden ones in memory:
//! `eval/golden/` stays as it is.
//!
//! `ANSWERED` lists the ones the engine still answers. A new one fails the test, and so does a
//! fixed one until its entry is removed.

use std::path::Path;

use kotev_domain::tender::Confidence;
use kotev_eval::golden::{Expect, GoldenQuestion, Set, load_set};
use kotev_eval::run::run_tender;
use kotev_eval::score::Status;

const DECOYS: &[(&str, &[&str])] = &[
    (
        "t01-gas-pipeline-2027",
        &[
            "Do we need a hydrotest plan for the pipeline?",
            "Is a certified crane operator needed for the river crossing?",
            "Do we have to employ a community liaison officer?",
            "Is there a minimum share capital for the Tenderer?",
            "Do we have to provide a bank reference with the financial statements?",
            "Do we have to provide a helicopter for the river crossing?",
            "Is a construction camp required for the workforce?",
            "Do we need an ISO 22301 certificate?",
            "Do we need ISO 9001 for the pipe mill?",
            "Is a quality manager one of the key positions?",
            "Do we have to submit a security plan for the right of way?",
            "Do we have to insure the Company's vehicles?",
            "Is a performance bond required from the contractor?",
            "Does the Tender Price have to include a contingency?",
            "Do we have to submit a training plan for the operators?",
            "Do we need a drone survey of the route?",
            "Do we need an archaeologist at the river crossing?",
            "How long is the warranty on the pipeline?",
            "What are the delay damages if completion is late?",
            "Do we have to supply spare parts for the compressor station?",
            "How many buses do we have to provide for the workforce?",
            "Is there a minimum wage for the construction workers?",
            "Do we have to open a bank account in the Republic?",
            "Is a visa needed for the project manager?",
            "Do we have to give a retention bond with the final invoice?",
            "Do we need a noise survey near the compressor station?",
            "Must the coating applicator hold NACE certification?",
            "Do we have to submit a commissioning plan with the technical proposal?",
            "Do we need a pipeline operating licence?",
            "Is a weld repair rate limit set for the mainline?",
        ],
    ),
    (
        "t02-offshore-maintenance-2027",
        &[
            "Do we need a scaffolding certificate for the offshore crews?",
            "Must our welders be certified for offshore work?",
            "Do we have to provide a standby vessel for the platform?",
            "Do our crane operators need offshore certificates?",
            "Is a bank guarantee required with the proposal?",
            "Do we need ISO 22301 for the contract?",
            "Do we have to do a noise assessment on the platforms?",
            "Do we have to pay for the helicopters to the platform?",
            "Is a diversity policy required with the proposal?",
            "Do we have to pay the living wage?",
            "Do we need Cyber Essentials certification?",
            "Is a parent company guarantee required?",
            "Do we need professional indemnity insurance?",
            "Is a drug and alcohol policy required for offshore personnel?",
            "Do we need an asbestos survey before maintenance starts?",
            "Are there penalties if a campaign finishes late?",
            "How long a warranty do we give on the coating?",
            "Do we have to buy the paint from a named manufacturer?",
            "Do our crews need hearing tests before they go offshore?",
            "What is the minimum age of our offshore crews?",
            "Do we have to provide a lifeboat for the crew?",
            "Do we have to appoint a full-time project director?",
            "Must we use our own accommodation vessel for the campaigns?",
            "Do we have to register with the tax authority in Kirkhaven?",
            "Is a carbon reduction plan part of the proposal?",
            "Do we have to translate the work packs?",
            "Must the pressure safety valves come from an approved manufacturer?",
            "Do we have to provide an interpreter for offshore meetings?",
            "Are we expected to store spare valves at our workshop?",
            "Do we have to submit monthly invoices through SAP?",
        ],
    ),
];

/// Each cites a clause on a neighbouring subject, and each is marked for review.
const ANSWERED: &[&str] = &[
    "Is a weld repair rate limit set for the mainline?",
    "Do our crews need hearing tests before they go offshore?",
    "Do we have to translate the work packs?",
];

#[test]
fn uc_14_a_plausible_question_about_something_the_tender_never_asks_for_is_not_found() {
    let golden = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/golden"));
    let tenders = load_set(golden, Set::Smoke).unwrap();
    let mut answered = Vec::new();
    for (id, decoys) in DECOYS {
        let mut tender = tenders.iter().find(|tender| tender.id == *id).unwrap().clone();
        tender.questions = decoys
            .iter()
            .map(|ask| GoldenQuestion { id: String::from("decoy"), ask: (*ask).to_owned(), expect: Expect::NotFound })
            .collect();
        let observed = run_tender(&tender, None).unwrap();
        for (decoy, reply) in decoys.iter().zip(&observed.answers) {
            if reply.status != Status::NotFound {
                let quote = reply.extracted.and_then(|at| observed.extracted.get(at)).map(|e| &e.quote);
                assert_eq!(reply.confidence, Confidence::Low, "{decoy} got a confident answer from {quote:?}");
                answered.push(*decoy);
            }
        }
    }
    assert_eq!(answered, ANSWERED, "the decoys the engine answers changed");
}
