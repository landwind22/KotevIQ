//! "How did you address this requirement?" (FR-97, UC-14).
//!
//! The answer has four fields: status, source (clause and page), evidence and confidence. Status
//! comes from tender state and its scoring rule (C-04), never from a model. A free-text question
//! is matched to a requirement by rules first, with an optional gated local-embedding fallback
//! capped at low confidence: the [`matching`](crate::matching) module says how. A
//! question that matches nothing is a decoy and gets "not found". So does a question that two
//! clauses fit equally well: a status read from either would be a guess.
//!
//! A match is high confidence only when the clause holds every content word of the question. Any
//! other match is low and marked for review.

use kotev_app::ports::Embedder;
use kotev_domain::ids::{DocId, ReqId};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Confidence, EvidenceRef, PageNo, Requirement, RequirementStatus, Score};
use kotev_domain::time::PlainDate;

pub use crate::matching::ClauseVectorCache;
use crate::matching::best_match_with_embedder_cached;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question<'a> {
    Requirement(ReqId),
    /// The user's own words.
    Text(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerStatus {
    Met,
    PartlyMet,
    NotMet,
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub doc_id: DocId,
    pub clause_ref: Option<String>,
    pub page: PageNo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: AnswerStatus,
    pub req_id: Option<ReqId>,
    pub source: Option<Source>,
    /// Unexpired evidence attached to the requirement.
    pub evidence: Vec<EvidenceRef>,
    pub confidence: Confidence,
}

impl Answer {
    /// Low confidence answers are marked for review (UC-14).
    pub fn needs_review(&self) -> bool {
        self.confidence == Confidence::Low
    }

    fn not_found() -> Self {
        Self {
            status: AnswerStatus::NotFound,
            req_id: None,
            source: None,
            evidence: Vec::new(),
            confidence: Confidence::Low,
        }
    }
}

/// Answers a question from the tender's state on `today`.
pub fn answer(state: &TenderState, question: Question<'_>, today: PlainDate) -> Answer {
    answer_with_embedder(state, question, today, None)
}

/// Answers a question from the tender's state on `today`, using an optional local embedder only
/// when rule matching returns `None` and the candidate still passes every hard refusal gate.
pub fn answer_with_embedder(
    state: &TenderState,
    question: Question<'_>,
    today: PlainDate,
    embedder: Option<&dyn Embedder>,
) -> Answer {
    answer_with_embedder_cached(state, question, today, embedder, None)
}

/// Answers a question from the tender's state on `today`, reusing caller-scoped clause vectors
/// across questions while preserving every hard refusal gate and the low-confidence cap.
pub fn answer_with_embedder_cached(
    state: &TenderState,
    question: Question<'_>,
    today: PlainDate,
    embedder: Option<&dyn Embedder>,
    cache: Option<&mut ClauseVectorCache>,
) -> Answer {
    match question {
        Question::Requirement(req_id) => state
            .requirements
            .get(&req_id)
            .map_or_else(Answer::not_found, |req| from_requirement(req, today, Confidence::High)),
        Question::Text(text) => match best_match_with_embedder_cached(state, text, embedder, cache) {
            Some((req, match_confidence)) => from_requirement(req, today, match_confidence),
            None => Answer::not_found(),
        },
    }
}

fn from_requirement(req: &Requirement, today: PlainDate, match_confidence: Confidence) -> Answer {
    if !req.is_live() {
        return Answer::not_found();
    }
    let status = match (req.status, req.score(today)) {
        (RequirementStatus::NotFound, _) => AnswerStatus::NotFound,
        (_, Score::Full) => AnswerStatus::Met,
        // Every document has run out. The tender asks for one that holds, so half a score is no "partly met" here.
        (RequirementStatus::Met, _) if !req.evidence.is_empty() => AnswerStatus::NotMet,
        (_, Score::Half | Score::Quarter) => AnswerStatus::PartlyMet,
        (_, Score::Zero) => AnswerStatus::NotMet,
    };
    Answer {
        status,
        req_id: Some(req.req_id),
        source: Some(Source { doc_id: req.doc_id, clause_ref: req.clause_ref.clone(), page: req.page }),
        evidence: req.evidence.iter().filter(|e| !e.is_expired(today)).cloned().collect(),
        confidence: match_confidence.min(req.confidence.unwrap_or(Confidence::Low)),
    }
}
