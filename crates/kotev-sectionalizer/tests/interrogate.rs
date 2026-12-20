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
fn uc_14_a_question_that_fits_two_look_alike_clauses_equally_is_not_found() {
    let hosting = state(vec![
        with_status(
            requirement(
                1,
                "5.1",
                4,
                "The Supplier must hold a current ISO 27001 certificate covering hosting services in the data centre.",
            ),
            RequirementStatus::Met,
            vec![evidence(1, Some("2027-12-31"))],
        ),
        requirement(
            2,
            "5.2",
            4,
            "The Supplier must hold a current ISO 22301 certificate covering hosting services in the data centre.",
        ),
    ]);
    let ask = "Do we need a business continuity certificate for the hosting services in the data centre?";
    let reply = answer(&hosting, Question::Text(ask), date(TODAY));
    assert_eq!((reply.status, reply.req_id, reply.source), (AnswerStatus::NotFound, None, None));
    let named = answer(&hosting, Question::Text("Is ISO 22301 needed for hosting?"), date(TODAY));
    assert_eq!((named.req_id, named.status), (Some(id(2)), AnswerStatus::NotMet));
}

#[test]
fn uc_14_a_tie_between_clauses_that_say_different_things_is_marked_for_review() {
    let site = state(vec![
        requirement(1, "6.1", 3, "The Contractor shall keep site safety records."),
        requirement(2, "6.7", 7, "The Contractor shall submit a site safety plan."),
    ]);
    let reply = answer(&site, Question::Text("Who is responsible for site safety?"), date(TODAY));
    assert_eq!((reply.req_id, reply.confidence), (Some(id(1)), Confidence::Low));
    assert!(reply.needs_review());
}

#[test]
fn uc_14_a_weak_match_on_scattered_words_is_not_found() {
    let security = state(vec![with_status(
        requirement(
            1,
            "3.4",
            5,
            "Tenderers must provide bid security in the form of a bank guarantee valid for 90 days.",
        ),
        RequirementStatus::Met,
        vec![evidence(1, Some("2027-12-31"))],
    )]);
    let reply = answer(&security, Question::Text("Do we have to provide a retention money guarantee?"), date(TODAY));
    assert_eq!((reply.status, reply.req_id), (AnswerStatus::NotFound, None));
}

#[test]
fn uc_14_a_weak_match_that_shares_a_phrase_still_answers_at_low_confidence() {
    let traffic = state(vec![requirement(
        1,
        "6.4",
        9,
        "The Contractor shall submit a traffic management plan for each road crossing.",
    )]);
    let reply =
        answer(&traffic, Question::Text("Is a traffic plan needed where the pipeline crosses roads?"), date(TODAY));
    assert_eq!((reply.req_id, reply.status, reply.confidence), (Some(id(1)), AnswerStatus::NotMet, Confidence::Low));
}

#[test]
fn uc_14_of_two_clauses_with_the_same_words_the_one_sharing_more_phrases_answers() {
    let managers = state(vec![
        requirement(
            1,
            "4.4(a)",
            5,
            "The site manager and the quality engineer shall each have ten years of experience.",
        ),
        requirement(
            2,
            "4.4(b)",
            5,
            "The quality manager and the site engineer shall each have ten years of experience.",
        ),
    ]);
    let reply = answer(&managers, Question::Text("How many years must the quality manager have?"), date(TODAY));
    assert_eq!(reply.req_id, Some(id(2)));
}

#[test]
fn uc_14_a_loose_match_is_low_confidence() {
    let reply = answer(&tender(), Question::Text("certificate for the drilling camp"), date(TODAY));
    assert_eq!(reply.status, AnswerStatus::NotFound);
    let loose = answer(&tender(), Question::Text("certificate submit drilling"), date(TODAY));
    assert_eq!(loose.req_id, Some(id(1)));
    assert_eq!(loose.confidence, Confidence::Low, "the clause says nothing of drilling");
}

fn met(req: Requirement) -> Requirement {
    with_status(req, RequirementStatus::Met, vec![evidence(1, Some("2027-12-31"))])
}

fn securities() -> TenderState {
    state(vec![
        met(requirement(1, "3.1", 4, "The Tenderer shall provide a bid bond of 2% of the tender sum.")),
        met(requirement(2, "3.2", 4, "The Tenderer shall hold a valid quality management certificate.")),
    ])
}

#[test]
fn t_wrong_met_a_question_about_another_kind_of_the_same_document_is_not_found() {
    for question in [
        "Did we provide a performance bond?",
        "Do we hold an environmental management certificate?",
        "Do we hold a security management certificate?",
    ] {
        let reply = answer(&securities(), Question::Text(question), date(TODAY));
        assert_eq!((reply.status, reply.req_id), (AnswerStatus::NotFound, None), "{question}");
    }
}

#[test]
fn uc_14_the_clause_a_question_names_still_answers_and_a_word_it_lacks_lowers_confidence() {
    let asked = |question: &str| {
        let reply = answer(&securities(), Question::Text(question), date(TODAY));
        (reply.req_id, reply.status, reply.confidence)
    };
    assert_eq!(asked("Did we provide the bid bond?"), (Some(id(1)), AnswerStatus::Met, Confidence::High));
    assert_eq!(
        asked("Do we hold a quality management certificate?"),
        (Some(id(2)), AnswerStatus::Met, Confidence::High)
    );
    assert_eq!(
        asked("Did we provide a bid bond for the crossing?"),
        (Some(id(1)), AnswerStatus::Met, Confidence::Low),
        "the clause says nothing of a crossing"
    );
    assert_eq!(
        asked("Does this RFP require a bid bond?"),
        (Some(id(1)), AnswerStatus::Met, Confidence::High),
        "document-type acronym RFP frames the question rather than acting as a clause anchor"
    );
}
