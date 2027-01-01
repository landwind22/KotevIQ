#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Classification (FR-03): the model's reply is untrusted data checked against the rules, and the
//! keyword table routes when no model is available.

use std::collections::BTreeSet;
use std::sync::Mutex;

use kotev_app::ports::{
    GenerationRequest, ParsedDocument, ParsedPage, PortError, PortErrorKind, PortResult, TextGenerator,
};
use kotev_domain::org::Department;
use kotev_domain::tender::{Confidence, PageNo};
use kotev_sectionalizer::{Basis, Candidate, Classification, ReviewReason, classify, scan};
use kotev_testkit::fixtures::sha;

/// A model that answers from a script and records every request it was sent.
struct ScriptedModel<F> {
    reply: F,
    requests: Mutex<Vec<GenerationRequest>>,
}

impl<F: Fn(&GenerationRequest) -> PortResult<String> + Send + Sync> ScriptedModel<F> {
    fn new(reply: F) -> Self {
        Self { reply, requests: Mutex::new(Vec::new()) }
    }
}

impl<F: Fn(&GenerationRequest) -> PortResult<String> + Send + Sync> TextGenerator for ScriptedModel<F> {
    fn generate_json(&self, request: &GenerationRequest) -> PortResult<String> {
        self.requests.lock().unwrap().push(request.clone());
        (self.reply)(request)
    }
}

fn replying(json: &'static str) -> ScriptedModel<impl Fn(&GenerationRequest) -> PortResult<String> + Send + Sync> {
    ScriptedModel::new(move |_| Ok(json.to_owned()))
}

fn candidate_from(text: &str, ocr_used: bool) -> Candidate {
    let page = ParsedPage {
        number: PageNo::MIN,
        text: text.to_owned(),
        heading_path: Vec::new(),
        ocr_used,
        ocr_confidence: None,
        page_kind: kotev_app::ports::PageKind::Native,
        blocks: Vec::new(),
    };
    let found =
        scan(&ParsedDocument { sha256: sha(1), pages: vec![page], margins: String::new(), ocr_provenance: None });
    assert_eq!(found.candidates.len(), 1, "{text}");
    found.candidates.into_iter().next().unwrap()
}

fn candidate(text: &str) -> Candidate {
    candidate_from(text, false)
}

const HSE_CLAUSE: &str = "The Contractor shall submit an HSE plan that meets ISO 45001.";

fn reasons(c: &Classification) -> Vec<ReviewReason> {
    c.review.iter().copied().collect()
}

#[test]
fn fr_03_without_a_model_keywords_route_at_medium_or_low_confidence() {
    let hse = classify(&candidate(HSE_CLAUSE), None);
    assert_eq!((hse.department, hse.confidence, hse.basis), (Department::Hse, Confidence::Medium, Basis::Keywords));
    assert_eq!(hse.review, BTreeSet::new());

    let finance = classify(&candidate("Bids shall include a priced bill of quantities."), None);
    assert_eq!((finance.department, finance.confidence), (Department::Finance, Confidence::Medium));

    let unknown = classify(&candidate("The bidder shall comply with the requirements herein."), None);
    assert_eq!(unknown.confidence, Confidence::Low);
    assert_eq!(reasons(&unknown), [ReviewReason::NoKeywordMatch]);

    let tied = classify(&candidate("The safety audit report shall be ready."), None);
    assert_eq!(tied.confidence, Confidence::Low);
    assert_eq!(reasons(&tied), [ReviewReason::AmbiguousKeywords]);
}

#[test]
fn fr_03_keyword_routing_takes_its_flags_from_the_obligation_words() {
    let pass_fail = classify(&candidate("Bids without a bid bond will be disqualified."), None);
    assert!(pass_fail.mandatory && pass_fail.pass_fail);
    let optional = classify(&candidate("A safety brochure should be included."), None);
    assert!(!optional.mandatory && !optional.pass_fail);
}

#[test]
fn uc_01_a_second_strong_department_shares_the_requirement() {
    let both = classify(
        &candidate("The Contractor shall submit an HSE plan to ISO 45001 and a priced bill of quantities."),
        None,
    );
    assert_eq!(both.department, Department::Finance);
    assert_eq!(both.shared, BTreeSet::from([Department::Hse]));
    let weak = classify(&candidate("The Contractor shall submit a priced bill of quantities for safety signs."), None);
    assert_eq!(weak.shared, BTreeSet::new());
}

#[test]
fn fr_03_a_reply_that_agrees_with_the_rules_keeps_the_model_confidence() {
    let model =
        replying(r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}"#);
    let c = classify(&candidate(HSE_CLAUSE), Some(&model));
    assert_eq!((c.department, c.confidence, c.basis), (Department::Hse, Confidence::High, Basis::Model));
    assert!(c.mandatory && !c.pass_fail && c.review.is_empty());
}

#[test]
fn fr_03_an_off_schema_reply_is_low_confidence_and_routed_by_keywords() {
    let long = format!(
        r#"{{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}}{}"#,
        " ".repeat(5_000)
    );
    let off_schema = [
        r#"{"department":"procurement","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}"#
            .to_owned(),
        r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high","status":"met"}"#
            .to_owned(),
        r#"{"department":"hse","mandatory":true,"pass_fail":false,"confidence":"high"}"#.to_owned(),
        r#"{"department":"hse","mandatory":"yes","pass_fail":false,"condition":null,"confidence":"high"}"#.to_owned(),
        r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"certain"}"#.to_owned(),
        "Sure! The department is HSE.".to_owned(),
        long,
    ];
    for reply in off_schema {
        let model = ScriptedModel::new(move |_| Ok(reply.clone()));
        let c = classify(&candidate(HSE_CLAUSE), Some(&model));
        assert_eq!(c.confidence, Confidence::Low);
        assert_eq!(reasons(&c), [ReviewReason::OffSchema]);
        assert_eq!((c.department, c.basis), (Department::Hse, Basis::Keywords));
    }
}

#[test]
fn fr_03_a_model_that_calls_a_shall_clause_optional_is_overruled_and_flagged() {
    let model =
        replying(r#"{"department":"hse","mandatory":false,"pass_fail":false,"condition":null,"confidence":"high"}"#);
    let c = classify(&candidate(HSE_CLAUSE), Some(&model));
    assert!(c.mandatory);
    assert_eq!(c.confidence, Confidence::Low);
    assert_eq!(reasons(&c), [ReviewReason::MandatoryDisagrees]);
}

#[test]
fn fr_41_a_model_that_misses_a_disqualifier_is_overruled_and_flagged() {
    let model =
        replying(r#"{"department":"finance","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}"#);
    let c = classify(&candidate("Bids without a bid bond will be disqualified."), Some(&model));
    assert!(c.pass_fail && c.mandatory);
    assert_eq!(reasons(&c), [ReviewReason::DisqualifierMissed]);
}

#[test]
fn fr_03_a_department_the_keywords_contradict_falls_back_to_the_keywords() {
    let model =
        replying(r#"{"department":"finance","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}"#);
    let c = classify(&candidate(HSE_CLAUSE), Some(&model));
    assert_eq!((c.department, c.confidence), (Department::Hse, Confidence::Low));
    assert_eq!(reasons(&c), [ReviewReason::DepartmentDisagrees]);
}

#[test]
fn fr_02_a_condition_is_kept_only_when_it_is_in_the_clause_word_for_word() {
    let clause = "The Contractor shall provide a hot work permit where welding is performed on site.";
    let quoted = replying(
        r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":"where welding is performed on site","confidence":"medium"}"#,
    );
    let c = classify(&candidate(clause), Some(&quoted));
    assert_eq!(c.condition.as_deref(), Some("where welding is performed on site"));
    assert_eq!(c.confidence, Confidence::Medium);

    let invented = replying(
        r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":"only for offshore work","confidence":"high"}"#,
    );
    let c = classify(&candidate(clause), Some(&invented));
    assert_eq!(c.condition, None);
    assert_eq!(reasons(&c), [ReviewReason::ConditionNotInQuote]);
}

#[test]
fn fr_03_an_unavailable_model_falls_back_to_keywords_and_a_failing_one_is_flagged() {
    let unavailable = ScriptedModel::new(|_| Err(PortError::new(PortErrorKind::Unavailable, "model not loaded")));
    let c = classify(&candidate(HSE_CLAUSE), Some(&unavailable));
    assert_eq!((c.basis, c.confidence), (Basis::Keywords, Confidence::Medium));

    let broken = ScriptedModel::new(|_| Err(PortError::new(PortErrorKind::Corrupt, "grammar violation")));
    let c = classify(&candidate(HSE_CLAUSE), Some(&broken));
    assert_eq!((c.basis, c.confidence), (Basis::Keywords, Confidence::Low));
    assert_eq!(reasons(&c), [ReviewReason::ModelError]);
}

#[test]
fn a_model_that_reports_low_confidence_sends_the_item_for_review() {
    let model =
        replying(r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"low"}"#);
    let c = classify(&candidate(HSE_CLAUSE), Some(&model));
    assert_eq!(reasons(&c), [ReviewReason::ModelUnsure]);
}

#[test]
fn ocr_text_caps_confidence_at_medium() {
    let model =
        replying(r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}"#);
    let c = classify(&candidate_from(HSE_CLAUSE, true), Some(&model));
    assert_eq!(c.confidence, Confidence::Medium);
    assert_eq!(reasons(&c), [ReviewReason::OcrText]);
}

#[test]
fn document_text_goes_only_into_the_user_part_of_the_request() {
    let model =
        replying(r#"{"department":"hse","mandatory":true,"pass_fail":false,"condition":null,"confidence":"high"}"#);
    classify(&candidate(HSE_CLAUSE), Some(&model));
    let requests = model.requests.lock().unwrap();
    let request = &requests[0];
    assert!(request.user.contains(HSE_CLAUSE));
    assert!(!request.system.contains("ISO 45001"));
    assert_eq!(request.json_schema, kotev_sectionalizer::classify::SCHEMA);
}
