#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! "How did you address this requirement?" (FR-97, UC-14). Status comes from tender state, and a
//! decoy gets "not found".

use std::collections::BTreeSet;

use kotev_domain::ids::ReqId;
use kotev_domain::state::TenderState;
use kotev_domain::tender::{
    Confidence, EvidenceRef, NonEmptyText, PageNo, Requirement, RequirementKind, RequirementStatus, Supersession,
    Weight,
};
use kotev_sectionalizer::{AnswerStatus, Question, Source, answer};
use kotev_testkit::fixtures::{date, evidence, id, ts};

fn requirement(n: u64, clause: &str, page: u32, quote: &str) -> Requirement {
    Requirement {
        req_id: id(n),
        doc_id: id(70),
        section_id: id(60),
        shared_with: BTreeSet::new(),
        clause_ref: Some(clause.to_owned()),
        page: PageNo::new(page).unwrap(),
        quote: NonEmptyText::new(quote).unwrap(),
        kind: RequirementKind::Requirement,
        mandatory: true,
        pass_fail: false,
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

fn with_status(mut req: Requirement, status: RequirementStatus, evidence: Vec<EvidenceRef>) -> Requirement {
    req.status = status;
    req.evidence = evidence;
    req
}

fn state(requirements: Vec<Requirement>) -> TenderState {
    TenderState { requirements: requirements.into_iter().map(|r| (r.req_id, r)).collect(), ..TenderState::default() }
}

fn tender() -> TenderState {
    state(vec![
        with_status(
            requirement(1, "4.2.1", 12, "The Contractor shall submit a valid ISO 14001 certificate."),
            RequirementStatus::Met,
            vec![evidence(1, Some("2027-12-31"))],
        ),
        requirement(2, "4.2.2", 12, "The Contractor shall hold ISO 9001 certification."),
        with_status(
            requirement(3, "6.1", 30, "Bids shall include a priced bill of quantities."),
            RequirementStatus::PartlyMet,
            Vec::new(),
        ),
    ])
}

const TODAY: &str = "2027-02-01";

#[test]
fn fr_97_an_answer_has_status_source_evidence_and_confidence() {
    let reply = answer(&tender(), Question::Requirement(id(1)), date(TODAY));
    assert_eq!(reply.status, AnswerStatus::Met);
    assert_eq!(
        reply.source,
        Some(Source { doc_id: id(70), clause_ref: Some("4.2.1".to_owned()), page: PageNo::new(12).unwrap() })
    );
    assert_eq!(reply.evidence, [evidence(1, Some("2027-12-31"))]);
    assert_eq!(reply.confidence, Confidence::High);
}

#[test]
fn fr_97_a_free_text_question_finds_its_clause_and_reads_status_from_state() {
    let reply = answer(&tender(), Question::Text("Do we need a valid ISO 14001 certificate?"), date(TODAY));
    assert_eq!(reply.req_id, Some(id(1)));
    assert_eq!(reply.status, AnswerStatus::Met);
    let priced = answer(&tender(), Question::Text("Is a priced bill of quantities needed?"), date(TODAY));
    assert_eq!((priced.req_id, priced.status), (Some(id(3)), AnswerStatus::PartlyMet));
    let open = answer(&tender(), Question::Text("ISO 9001 certification"), date(TODAY));
    assert_eq!((open.req_id, open.status), (Some(id(2)), AnswerStatus::NotMet));
}

#[test]
fn uc_14_a_decoy_question_is_answered_not_found() {
    for decoy in [
        "Does the tender require ISO 27001 certification?",
        "How many drilling rigs must we mobilise?",
        "Is a parent company guarantee needed?",
        "?",
    ] {
        let reply = answer(&tender(), Question::Text(decoy), date(TODAY));
        assert_eq!(reply.status, AnswerStatus::NotFound, "{decoy}");
        assert_eq!((reply.source, reply.req_id), (None, None), "{decoy}");
        assert_eq!(reply.evidence, Vec::new());
    }
    let unknown = answer(&tender(), Question::Requirement(id::<ReqId>(99)), date(TODAY));
    assert_eq!(unknown.status, AnswerStatus::NotFound);
}

#[test]
fn t_wrong_met_met_with_only_expired_evidence_answers_not_met() {
    let expired = state(vec![with_status(
        requirement(1, "4.2.1", 12, "The Contractor shall submit a valid ISO 14001 certificate."),
        RequirementStatus::Met,
        vec![evidence(1, Some("2027-01-31"))],
    )]);
    let reply = answer(&expired, Question::Requirement(id(1)), date(TODAY));
    assert_eq!(reply.status, AnswerStatus::NotMet);
    assert_eq!(reply.evidence, Vec::new());
}

#[test]
fn uc_14_a_withdrawn_requirement_is_not_found() {
    let mut withdrawn = requirement(1, "4.2.1", 12, "The Contractor shall submit a valid ISO 14001 certificate.");
    withdrawn.superseded = Some(Supersession::Withdrawn);
    let reply = answer(&state(vec![withdrawn]), Question::Text("valid ISO 14001 certificate"), date(TODAY));
    assert_eq!(reply.status, AnswerStatus::NotFound);
}

#[test]
fn uc_14_low_confidence_is_marked_for_review() {
    let mut unsure = requirement(1, "4.2.1", 12, "The Contractor shall submit a valid ISO 14001 certificate.");
    unsure.confidence = Some(Confidence::Low);
    let reply = answer(&state(vec![unsure]), Question::Requirement(id(1)), date(TODAY));
    assert!(reply.needs_review());
    let sure = answer(&tender(), Question::Requirement(id(1)), date(TODAY));
    assert!(!sure.needs_review());
}

#[test]
fn uc_14_a_loose_match_is_low_confidence() {
    let reply = answer(&tender(), Question::Text("certificate for the drilling camp"), date(TODAY));
    assert_eq!(reply.status, AnswerStatus::NotFound);
    let loose = answer(&tender(), Question::Text("certificate submit drilling"), date(TODAY));
    assert_eq!(loose.req_id, Some(id(1)));
    assert_eq!(loose.confidence, Confidence::Medium);
}
