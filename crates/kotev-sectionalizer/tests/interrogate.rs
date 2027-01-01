#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! "How did you address this requirement?" (FR-97, UC-14). Status comes from tender state, and a
//! decoy gets "not found".

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use kotev_app::ports::{Embedder, PortError, PortErrorKind, PortResult};
use kotev_domain::ids::ReqId;
use kotev_domain::state::TenderState;
use kotev_domain::tender::{
    Confidence, EvidenceRef, NonEmptyText, PageNo, Requirement, RequirementKind, RequirementStatus, Supersession,
    Weight,
};
use kotev_sectionalizer::{
    AnswerStatus, ClauseVectorCache, Question, Source, answer, answer_with_embedder, answer_with_embedder_cached,
};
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
    let ask = "Which certificate do we need for the hosting services in the data centre?";
    let reply = answer(&hosting, Question::Text(ask), date(TODAY));
    assert_eq!((reply.status, reply.req_id, reply.source), (AnswerStatus::NotFound, None, None));
    // ISO 22301 is the business continuity standard, so this one is not equal.
    let ask = "Do we need a business continuity certificate for the hosting services in the data centre?";
    let told_apart = answer(&hosting, Question::Text(ask), date(TODAY));
    assert_eq!((told_apart.req_id, told_apart.confidence), (Some(id(2)), Confidence::Low));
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
    let loose = answer(&tender(), Question::Text("Do we submit an ISO 14001 certificate for drilling?"), date(TODAY));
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

fn asked(state: &TenderState, question: &str) -> (Option<ReqId>, AnswerStatus, Confidence) {
    let reply = answer(state, Question::Text(question), date(TODAY));
    (reply.req_id, reply.status, reply.confidence)
}

const NOT_FOUND: (Option<ReqId>, AnswerStatus, Confidence) = (None, AnswerStatus::NotFound, Confidence::Low);

#[test]
fn fr_97_another_name_for_the_same_thing_finds_the_clause_at_low_confidence() {
    let commercial = state(vec![
        met(requirement(1, "7.3", 9, "Tenderers shall not propose any advance payment.")),
        met(requirement(2, "7.4", 9, "Delay damages of 0.1% of the Contract Price per day shall apply.")),
        met(requirement(3, "7.5", 9, "The Tenderer shall submit audited accounts for three years.")),
    ]);
    for (question, clause) in [
        ("Can we ask for a down payment?", 1),
        ("What is the penalty per day if we are late?", 2),
        ("How many years of financial statements do they want?", 3),
    ] {
        assert_eq!(asked(&commercial, question), (Some(id(clause)), AnswerStatus::Met, Confidence::Low), "{question}");
    }
}

#[test]
fn t_wrong_met_a_standard_the_question_names_must_be_in_the_clause() {
    let general = state(vec![met(requirement(
        1,
        "6.1",
        7,
        "The Contractor shall operate a documented safety management system certified by an accredited body.",
    ))]);
    assert_eq!(asked(&general, "Do we hold a certified safety management system to ISO 45001?"), NOT_FOUND);
    // The other way round the clause says more than the question asks, and answers it.
    let named = state(vec![met(requirement(1, "6.1", 7, "The Contractor shall hold an ISO 45001 certificate."))]);
    let reply = asked(&named, "Do we need a certified safety management system?");
    assert_eq!(reply, (Some(id(1)), AnswerStatus::Met, Confidence::Low));
}

#[test]
fn fr_97_a_standard_is_the_same_standard_with_or_without_its_year_of_edition() {
    let quality = state(vec![met(requirement(1, "4.1", 5, "You must hold a current ISO 9001 certificate."))]);
    let reply = asked(&quality, "Do we need an ISO 9001:2015 certificate?");
    assert_eq!(reply, (Some(id(1)), AnswerStatus::Met, Confidence::Low));
    let data = state(vec![met(requirement(1, "4.2", 5, "You must hold a current ISO/IEC 27001:2022 certificate."))]);
    let reply = asked(&data, "Do we need an ISO 27001 certificate?");
    assert_eq!((reply.0, reply.1), (Some(id(1)), AnswerStatus::Met));
}

#[test]
fn t_wrong_met_a_particular_thing_the_question_names_must_be_in_the_clause() {
    let offshore = state(vec![met(requirement(
        1,
        "2.1",
        2,
        "All offshore crews shall complete permit to work training before they travel offshore.",
    ))]);
    assert_eq!(asked(&offshore, "Must our offshore crews complete training in first aid?"), NOT_FOUND);
    let trained = asked(&offshore, "Must our offshore crews complete training in the permit to work?");
    assert_eq!((trained.0, trained.1), (Some(id(1)), AnswerStatus::Met));
}

#[test]
fn t_wrong_met_a_clause_that_holds_only_half_of_what_is_asked_is_not_the_answer() {
    let cover = state(vec![met(requirement(1, "7.4", 9, "The Contractor shall maintain insurance for the Works."))]);
    assert_eq!(asked(&cover, "Do we have to insure the vehicles?"), NOT_FOUND);
}

#[test]
fn uc_14_two_clauses_that_mean_the_question_equally_well_are_not_found() {
    let bonds = state(vec![
        met(requirement(1, "3.1", 4, "The Tenderer shall provide a bid bond with its Tender.")),
        met(requirement(2, "3.2", 4, "The Contractor shall provide a performance bond on award.")),
    ]);
    assert_eq!(asked(&bonds, "Which guarantee do we need?"), NOT_FOUND);
    let one = asked(&bonds, "Which performance guarantee do we need?");
    assert_eq!((one.0, one.2), (Some(id(2)), Confidence::Low));
}

#[test]
fn t_wrong_met_what_the_asker_wants_to_know_does_not_choose_between_two_clauses() {
    // Each clause holds the validity and a number of days. Only the second names "how long" first.
    let validity = state(vec![
        met(requirement(1, "3.1", 4, "Tenders shall remain valid for 120 days.")),
        met(requirement(
            2,
            "3.4",
            5,
            "For a period of 28 days beyond the tender validity the bond shall stay in force.",
        )),
    ]);
    assert_eq!(asked(&validity, "How long must our tender remain open for acceptance?"), NOT_FOUND);
}

#[test]
fn fr_97_the_flags_of_a_requirement_answer_whether_it_can_sink_the_bid() {
    let mut turnover = met(requirement(1, "4.3", 5, "Annual turnover shall be not less than USD 150 million."));
    turnover.pass_fail = true;
    let growth = met(requirement(2, "4.4", 5, "The Tenderer shall state its expected annual turnover for next year."));
    let finance = state(vec![turnover, growth]);
    let reply = asked(&finance, "Below which yearly revenue are we disqualified?");
    assert_eq!((reply.0, reply.2), (Some(id(1)), Confidence::Low));
}

#[test]
fn t_wrong_met_french_preposition_en_does_not_match_standard_but_uppercase_en_does() {
    let iso = state(vec![met(requirement(1, "4.1", 5, "The Contractor shall hold an ISO 9001 certificate."))]);
    assert_eq!(asked(&iso, "Les prix en euros"), NOT_FOUND);
    let en_std = state(vec![met(requirement(1, "4.2", 5, "Material certificates shall follow EN 10204."))]);
    let reply = asked(&en_std, "Which standard applies to material certificates?");
    assert_eq!(reply.0, Some(id(1)));
}

#[test]
fn t_wrong_met_extra_subjects_tie_break_never_promotes_to_high_confidence() {
    let plans = state(vec![
        met(requirement(1, "5.1", 5, "The Contractor shall provide a quality plan for design.")),
        requirement(2, "5.2", 6, "The Contractor shall provide a quality plan for the subcontractor."),
    ]);
    let reply = asked(&plans, "Do we have to provide a quality plan?");
    assert_eq!((reply.0, reply.2), (Some(id(1)), Confidence::Low));
}

#[test]
fn t_wrong_met_ocr_space_join_recovers_split_word_without_crossing_punctuation() {
    let split = state(vec![met(requirement(
        1,
        "G1",
        1,
        "The Tenderer shall state the value it guaran tees for each parameter.",
    ))]);
    assert_eq!(asked(&split, "Where do we state the value we guarantee?").0, Some(id(1)));
    let punctuated = state(vec![met(requirement(
        1,
        "9.1",
        2,
        "The cabinet shall be painted black. List the serial numbers in Form 2.",
    ))]);
    assert_eq!(asked(&punctuated, "Is there a blacklist?"), NOT_FOUND);
    let turn_over =
        state(vec![met(requirement(1, "9.2", 2, "The Contractor shall turn over the keys on completion."))]);
    assert_eq!(asked(&turn_over, "What is the minimum turnover?"), NOT_FOUND);
}

struct StubEmbedder {
    calls: AtomicUsize,
    vectors: Vec<Vec<f32>>,
    fail: bool,
}

impl StubEmbedder {
    fn returning(vectors: Vec<Vec<f32>>) -> Self {
        Self { calls: AtomicUsize::new(0), vectors, fail: false }
    }

    fn failing() -> Self {
        Self { calls: AtomicUsize::new(0), vectors: Vec::new(), fail: true }
    }
}

impl Embedder for StubEmbedder {
    fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if self.fail {
            return Err(PortError::new(PortErrorKind::Unavailable, "offline"));
        }
        Ok(self.vectors.iter().take(texts.len()).cloned().collect())
    }
}

fn ask_hybrid(
    state: &TenderState,
    question: &str,
    embedder: &dyn Embedder,
) -> (Option<ReqId>, AnswerStatus, Confidence) {
    let reply = answer_with_embedder(state, Question::Text(question), date(TODAY), Some(embedder));
    (reply.req_id, reply.status, reply.confidence)
}

#[test]
fn fr_97_hybrid_fallback_resolves_paraphrase_at_low_confidence() {
    let s = state(vec![
        met(requirement(1, "4.1", 3, "The supplier shall maintain an accredited calibration laboratory.")),
        met(requirement(2, "4.2", 4, "The supplier shall publish quarterly community newsletters.")),
    ]);
    assert_eq!(asked(&s, "Who maintains the metrology lab?"), NOT_FOUND);
    let emb = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![0.9, 0.1], vec![0.1, 0.9]]);
    let reply = ask_hybrid(&s, "Who maintains the metrology lab?", &emb);
    assert_eq!(reply, (Some(id(1)), AnswerStatus::Met, Confidence::Low));
    assert_eq!(emb.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn t_wrong_met_hybrid_hard_gates_block_cosine_one_decoys_without_calling_embedder() {
    let s = state(vec![
        met(requirement(1, "4.1", 3, "The Contractor shall hold ISO 9001 certification.")),
        met(requirement(2, "4.2", 4, "The Contractor shall provide a bid bond.")),
        met(requirement(3, "5.5", 6, "Pressure safety valves removed for overhaul must be tested and recertified.")),
    ]);
    let emb = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![1.0, 0.0], vec![1.0, 0.0], vec![1.0, 0.0]]);
    for decoy in [
        "Do we need ISO 14001 certification?",
        "Must we submit a performance bond?",
        "Must the pressure safety valves come from an approved manufacturer?",
        "?",
    ] {
        assert_eq!(ask_hybrid(&s, decoy, &emb), NOT_FOUND, "{decoy}");
    }
    assert_eq!(emb.calls.load(Ordering::Relaxed), 0);
}

#[test]
fn uc_14_hybrid_refuses_close_margin_and_look_alike_rivals() {
    let s = state(vec![
        met(requirement(1, "4.1", 3, "The Contractor shall maintain facility alpha.")),
        met(requirement(2, "4.2", 4, "The Contractor shall maintain facility beta.")),
    ]);
    let close = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![0.80, 0.60], vec![0.76, 0.649_92]]);
    assert_eq!(ask_hybrid(&s, "Which depot stays open?", &close), NOT_FOUND);

    let look_alike = state(vec![
        met(requirement(1, "5.1", 4, "The Supplier must hold ISO 27001 certification for hosting.")),
        met(requirement(2, "5.2", 4, "The Supplier must hold ISO 22301 certification for hosting.")),
    ]);
    let rival = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![0.85, 0.526_78], vec![0.77, 0.638_04]]);
    assert_eq!(ask_hybrid(&look_alike, "Which hosting approval applies?", &rival), NOT_FOUND);
}

#[test]
fn uc_14_hybrid_degrades_to_not_found_on_error_or_malformed_vectors() {
    let s = state(vec![met(requirement(1, "4.1", 3, "The supplier shall maintain a workshop."))]);
    let cases = [
        ("offline", StubEmbedder::failing()),
        ("wrong-count", StubEmbedder::returning(vec![vec![1.0, 0.0]])),
        ("dim-mismatch", StubEmbedder::returning(vec![vec![1.0, 0.0], vec![1.0]])),
        ("non-finite", StubEmbedder::returning(vec![vec![f32::NAN, 0.0], vec![1.0, 0.0]])),
        ("zero-norm", StubEmbedder::returning(vec![vec![0.0, 0.0], vec![1.0, 0.0]])),
    ];
    for (label, emb) in &cases {
        assert_eq!(ask_hybrid(&s, "Who runs the depot?", emb), NOT_FOUND, "{label}");
    }
}

struct BatchRecordingEmbedder {
    batch_sizes: std::sync::Mutex<Vec<usize>>,
    second_dim: usize,
}

impl Embedder for BatchRecordingEmbedder {
    fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
        let mut sizes = self.batch_sizes.lock().unwrap();
        let batch_index = sizes.len();
        sizes.push(texts.len());
        let dim = if batch_index == 0 { 2 } else { self.second_dim };
        Ok(texts
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let mut v = vec![0.0_f32; dim];
                v[0] = if batch_index == 0 && i == 0 {
                    1.0
                } else if batch_index == 0 && i == 1 {
                    0.95
                } else {
                    0.2
                };
                if dim > 1 {
                    v[1] = if batch_index == 0 && i == 0 {
                        0.0
                    } else if batch_index == 0 && i == 1 {
                        0.3
                    } else {
                        0.98
                    };
                }
                v
            })
            .collect())
    }
}

#[test]
fn uc_14_hybrid_batches_multiple_requests_handles_oversized_quote_and_rejects_dim_drift() {
    let clauses: Vec<Requirement> = (1_u64..=10)
        .map(|n| {
            met(requirement(
                n,
                &format!("4.{n}"),
                u32::try_from(n).unwrap(),
                &format!("The supplier shall inspect valve {n}."),
            ))
        })
        .collect();
    let multi = BatchRecordingEmbedder { batch_sizes: std::sync::Mutex::new(Vec::new()), second_dim: 2 };
    assert_eq!(
        ask_hybrid(&state(clauses.clone()), "Who checks equipment?", &multi),
        (Some(id(1)), AnswerStatus::Met, Confidence::Low)
    );
    assert_eq!(*multi.batch_sizes.lock().unwrap(), vec![8, 3]);

    let drift = BatchRecordingEmbedder { batch_sizes: std::sync::Mutex::new(Vec::new()), second_dim: 3 };
    assert_eq!(ask_hybrid(&state(clauses), "Who checks equipment?", &drift), NOT_FOUND);
    assert_eq!(*drift.batch_sizes.lock().unwrap(), vec![8, 3]);

    let oversized_quote = format!("The supplier shall maintain {}", "x".repeat(6_200));
    let byte_split = state(vec![
        met(requirement(1, "4.1", 1, &oversized_quote)),
        met(requirement(2, "4.2", 2, "The supplier shall inspect a depot.")),
    ]);
    let split_emb = BatchRecordingEmbedder { batch_sizes: std::sync::Mutex::new(Vec::new()), second_dim: 2 };
    assert_eq!(ask_hybrid(&byte_split, "Who checks equipment?", &split_emb), NOT_FOUND);
    assert_eq!(*split_emb.batch_sizes.lock().unwrap(), vec![1, 1, 1]);
}

#[test]
fn fr_97_personnel_kind_concepts_answer_generic_role_questions() {
    for (clause, question) in [
        ("The project manager shall have ten years of experience.", "What experience must the manager have?"),
        ("The safety officer shall inspect the site daily.", "What must the officer inspect daily?"),
        ("The site engineer shall sign every inspection sheet.", "What must the engineer sign?"),
        ("The site superintendent shall inspect the site daily.", "What must the superintendent inspect daily?"),
    ] {
        let s = state(vec![met(requirement(1, "4.1", 1, clause))]);
        assert_eq!(asked(&s, question), (Some(id(1)), AnswerStatus::Met, Confidence::High), "{question}");
    }
    for (clause, question) in [
        ("The safety officer shall inspect the site.", "What must the manager inspect?"),
        ("The HSE manager shall inspect the site.", "What must the officer inspect?"),
        ("The safety adviser shall inspect the site.", "What must the manager inspect?"),
        ("The safety adviser shall inspect the site.", "What must the officer inspect?"),
        ("The project director shall inspect the site.", "What must the manager inspect?"),
    ] {
        let s = state(vec![met(requirement(1, "4.1", 1, clause))]);
        assert_eq!(asked(&s, question), NOT_FOUND, "{clause} vs {question}");
    }
    let competition = state(vec![
        met(requirement(1, "4.1", 1, "The safety officer shall attend the weekly meeting.")),
        met(requirement(2, "4.2", 2, "The project manager shall attend the weekly meeting.")),
    ]);
    assert_eq!(
        asked(&competition, "Must the manager attend the weekly meeting?"),
        (Some(id(2)), AnswerStatus::Met, Confidence::High)
    );
}

#[test]
fn t_wrong_met_compound_kind_excludes_document_heads_and_french_tail_nouns() {
    let emb = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![1.0, 0.0]]);
    for (clause, question) in [
        ("The Contractor shall submit an HSE plan for the site.", "Do we need a hydrotest plan for the site?"),
        ("The Contractor shall maintain a safety policy on site.", "Do we need a privacy policy on site?"),
        ("The Contractor shall maintain safety policies on site.", "Do we need a privacy policy on site?"),
        ("The Contractor shall maintain safety policies on site.", "Do we need privacy policies on site?"),
        (
            "The Tenderer shall hold building contractor licences for the site.",
            "Do we need an operating licence for the site?",
        ),
        ("The Contractor shall submit a quality plan for the site.", "Do we need a hydrotest plan for the site?"),
    ] {
        let s = state(vec![met(requirement(1, "4.1", 1, clause))]);
        assert_eq!(asked(&s, question), NOT_FOUND, "{question}");
        assert_eq!(ask_hybrid(&s, question, &emb), NOT_FOUND, "{question}");
    }
    assert_eq!(emb.calls.load(Ordering::Relaxed), 0);

    for (clause, question) in [
        ("Le soumissionnaire doit fournir une garantie de soumission.", "Quelle est la date de soumission ?"),
        ("Le soumissionnaire doit fournir une caution de soumission.", "Quelle est la date de soumission ?"),
    ] {
        let s = state(vec![met(requirement(1, "4.1", 1, clause))]);
        assert_eq!(asked(&s, question), NOT_FOUND, "{question}");
    }

    for (clause, question, expected_conf) in [
        (
            "The planning engineer shall prepare a plan for the site.",
            "Do we need a detailed plan for the site?",
            Confidence::Low,
        ),
        (
            "The Contractor shall submit a reporting structure and a report for the site.",
            "Do we need a detailed report for the site?",
            Confidence::Low,
        ),
        (
            "The Contractor shall submit a quality plan for the site.",
            "Do we need a quality plan for the site?",
            Confidence::High,
        ),
    ] {
        let s = state(vec![met(requirement(1, "4.1", 1, clause))]);
        assert_eq!(asked(&s, question), (Some(id(1)), AnswerStatus::Met, expected_conf), "{question}");
    }
}

#[test]
fn t_wrong_met_si_units_are_hard_gated_across_rules_and_hybrid_while_preserving_synonyms() {
    let kv = state(vec![met(requirement(1, "4.1", 1, "The generator shall be rated 35 kV."))]);
    let emb = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![1.0, 0.0]]);
    for question in ["Must the generator be rated 35 MW?", "For the generator, must it be rated 35 MW?"] {
        assert_eq!(asked(&kv, question), NOT_FOUND, "{question}");
        assert_eq!(ask_hybrid(&kv, question, &emb), NOT_FOUND, "{question}");
    }
    assert_eq!(emb.calls.load(Ordering::Relaxed), 0);

    let mw = state(vec![met(requirement(1, "4.2", 1, "The generator shall be rated 35 megawatts."))]);
    assert_eq!(asked(&mw, "Must the generator be rated 35 MW?"), (Some(id(1)), AnswerStatus::Met, Confidence::Low));
}

#[test]
fn fr_97_hybrid_cache_reuses_clause_vectors_invalidates_on_quote_change_and_rejects_dim_drift() {
    struct RecordingEmbedder {
        batches: std::sync::Mutex<Vec<Vec<String>>>,
        dim: std::sync::atomic::AtomicUsize,
    }
    impl Embedder for RecordingEmbedder {
        fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
            self.batches.lock().unwrap().push(texts.iter().map(|t| (*t).to_owned()).collect());
            let dim = self.dim.load(Ordering::Relaxed);
            Ok(texts
                .iter()
                .map(|t| {
                    let mut v = vec![0.0_f32; dim];
                    if t.contains("workshop") || t.contains("50 km") || t.contains("locally") {
                        v[0] = 1.0;
                    } else {
                        v[1] = 1.0;
                    }
                    v
                })
                .collect())
        }
    }

    let s = state(vec![
        met(requirement(1, "4.1", 1, "Works shall be fabricated within 50 km of the plant.")),
        met(requirement(2, "4.2", 2, "The supplier shall maintain a marine wharf.")),
    ]);
    let emb =
        RecordingEmbedder { batches: std::sync::Mutex::new(Vec::new()), dim: std::sync::atomic::AtomicUsize::new(2) };
    let mut cache = ClauseVectorCache::new();

    let first = answer_with_embedder_cached(
        &s,
        Question::Text("Must work be done locally?"),
        date("2027-02-01"),
        Some(&emb),
        Some(&mut cache),
    );
    assert_eq!((first.req_id, first.status, first.confidence), (Some(id(1)), AnswerStatus::Met, Confidence::Low));
    assert_eq!(cache.len(), 2);
    assert_eq!(emb.batches.lock().unwrap()[0].len(), 3);

    let second = answer_with_embedder_cached(
        &s,
        Question::Text("Must fabrication happen locally?"),
        date("2027-02-01"),
        Some(&emb),
        Some(&mut cache),
    );
    assert_eq!((second.req_id, second.status, second.confidence), (Some(id(1)), AnswerStatus::Met, Confidence::Low));
    assert_eq!(emb.batches.lock().unwrap()[1], vec!["Must fabrication happen locally?".to_owned()]);

    let updated = state(vec![
        met(requirement(1, "4.1", 1, "Works shall be fabricated at a regional workshop.")),
        met(requirement(2, "4.2", 2, "The supplier shall maintain a marine wharf.")),
    ]);
    let third = answer_with_embedder_cached(
        &updated,
        Question::Text("Must work be done locally?"),
        date("2027-02-01"),
        Some(&emb),
        Some(&mut cache),
    );
    assert_eq!((third.req_id, third.status, third.confidence), (Some(id(1)), AnswerStatus::Met, Confidence::Low));
    assert_eq!(emb.batches.lock().unwrap()[2].len(), 2);

    let sub = cache.subset(&BTreeSet::from([id(2)]));
    assert_eq!(sub.len(), 1);

    emb.dim.store(3, Ordering::Relaxed);
    let drifted = answer_with_embedder_cached(
        &updated,
        Question::Text("Must fabrication happen locally?"),
        date("2027-02-01"),
        Some(&emb),
        Some(&mut cache),
    );
    assert_eq!((drifted.req_id, drifted.status, drifted.confidence), NOT_FOUND);
    assert_eq!(cache.len(), 2);

    let other_tender = state(vec![met(requirement(10, "9.1", 1, "Bespoke cranes operate during night shifts."))]);
    let mixed_dim = StubEmbedder::returning(vec![vec![1.0, 0.0, 0.0], vec![0.0, 1.0]]);
    let rejected = answer_with_embedder_cached(
        &other_tender,
        Question::Text("Do cranes run after dusk?"),
        date("2027-02-01"),
        Some(&mixed_dim),
        Some(&mut cache),
    );
    assert_eq!((rejected.req_id, rejected.status, rejected.confidence), NOT_FOUND);
    assert_eq!(cache.len(), 2);
}

#[test]
fn t_wrong_met_french_post_nominal_doc_kinds_are_hard_gated_across_rules_and_hybrid() {
    let emb = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![1.0, 0.0]]);
    for (clause, question) in [
        (
            "Le soumissionnaire doit fournir une garantie de soumission.",
            "Faut-il fournir une garantie de bonne exécution ?",
        ),
        ("L'entrepreneur doit remettre un plan de levage.", "Faut-il remettre un plan de sécurité ?"),
        (
            "Le fournisseur doit présenter un certificat d'étalonnage.",
            "Faut-il présenter un certificat de conformité ?",
        ),
        (
            "Le soumissionnaire doit joindre une attestation d'assurance.",
            "Faut-il joindre une attestation de régularité fiscale ?",
        ),
    ] {
        let s = state(vec![met(requirement(1, "4.1", 1, clause))]);
        assert_eq!(asked(&s, question), NOT_FOUND, "{clause} vs {question}");
        assert_eq!(ask_hybrid(&s, question, &emb), NOT_FOUND, "{clause} vs {question}");
    }
    assert_eq!(emb.calls.load(Ordering::Relaxed), 0);

    for (clause, question) in [
        ("Le soumissionnaire doit fournir une garantie de soumission.", "Faut-il fournir une garantie de soumission ?"),
        (
            "Le fournisseur doit présenter un certificat de conformité ISO 9001.",
            "Faut-il présenter un certificat de conformité ISO 9001 ?",
        ),
        ("L'entrepreneur doit remettre un plan de sécurité du site.", "Faut-il remettre un plan de sécurité ?"),
    ] {
        let s = state(vec![met(requirement(1, "4.1", 1, clause))]);
        assert_eq!(asked(&s, question), (Some(id(1)), AnswerStatus::Met, Confidence::High), "{clause} vs {question}");
    }

    let form_d = state(vec![met(requirement(1, "4.1", 1, "Form D lists subcontractors."))]);
    assert_eq!(asked(&form_d, "Form D names subcontractors?"), (Some(id(1)), AnswerStatus::Met, Confidence::Low));
}

#[test]
fn fr_97_uk_and_us_licence_spellings_match_and_gate_symmetrically() {
    let uk = state(vec![met(requirement(1, "4.1", 1, "The Contractor shall hold a valid operating licence."))]);
    assert_eq!(asked(&uk, "Do we need an operating license?"), (Some(id(1)), AnswerStatus::Met, Confidence::Low));
    let us = state(vec![met(requirement(1, "4.1", 1, "The Contractor shall hold a valid operating license."))]);
    assert_eq!(asked(&us, "Do we need an operating licence?"), (Some(id(1)), AnswerStatus::Met, Confidence::Low));
    let emb = StubEmbedder::returning(vec![vec![1.0, 0.0], vec![1.0, 0.0]]);
    assert_eq!(asked(&uk, "Do we need a mining license?"), NOT_FOUND);
    assert_eq!(ask_hybrid(&uk, "Do we need a mining license?", &emb), NOT_FOUND);
    assert_eq!(emb.calls.load(Ordering::Relaxed), 0);
}
