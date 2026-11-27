//! "How did you address this requirement?" (FR-97, UC-14).
//!
//! The answer has four fields: status, source (clause and page), evidence and confidence. Status
//! comes from tender state and its scoring rule (C-04), never from a model. A free-text question
//! is matched to a requirement by rules: every number and acronym in the question must appear in
//! the requirement, and at least half its content words. A question that matches nothing is a
//! decoy and gets "not found".

use kotev_domain::ids::{DocId, ReqId};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Confidence, EvidenceRef, PageNo, Requirement, RequirementStatus, Score};
use kotev_domain::time::PlainDate;

use crate::text::words;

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

/// Words that carry no meaning for matching a question to a clause.
const STOPWORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "and",
    "or",
    "of",
    "to",
    "in",
    "on",
    "for",
    "with",
    "by",
    "at",
    "from",
    "as",
    "is",
    "are",
    "be",
    "been",
    "was",
    "were",
    "this",
    "that",
    "these",
    "those",
    "it",
    "its",
    "we",
    "our",
    "us",
    "you",
    "your",
    "they",
    "their",
    "do",
    "does",
    "did",
    "have",
    "has",
    "had",
    "any",
    "all",
    "each",
    "shall",
    "must",
    "should",
    "will",
    "would",
    "can",
    "could",
    "may",
    "need",
    "needs",
    "required",
    "require",
    "requires",
    "requirement",
    "tender",
    "bid",
    "bidder",
    "bidders",
    "contractor",
    "what",
    "which",
    "who",
    "how",
    "when",
    "where",
    "why",
    "there",
    "if",
    "not",
    "no",
    "yes",
    "about",
    "than",
    "also",
    "such",
    "per",
    "valid",
    "address",
    "addressed",
];

/// A share is "at least `num`/`den`" when `part * den >= whole * num`.
const MATCH_MIN: (usize, usize) = (1, 2);
const MEDIUM_MIN: (usize, usize) = (2, 3);
const HIGH_MIN: (usize, usize) = (4, 5);

/// Answers a question from the tender's state on `today`.
pub fn answer(state: &TenderState, question: Question<'_>, today: PlainDate) -> Answer {
    match question {
        Question::Requirement(req_id) => state
            .requirements
            .get(&req_id)
            .map_or_else(Answer::not_found, |req| from_requirement(req, today, Confidence::High)),
        Question::Text(text) => match best_match(state, text) {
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
        (_, Score::Half) => AnswerStatus::PartlyMet,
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

fn stem(word: &str) -> String {
    match word.strip_suffix('s') {
        Some(stem) if word.len() > 3 && !word.ends_with("ss") => stem.to_owned(),
        _ => word.to_owned(),
    }
}

fn content_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> =
        words(text).into_iter().filter(|w| !STOPWORDS.contains(&w.as_str())).map(|w| stem(&w)).collect();
    out.sort();
    out.dedup();
    out
}

/// Numbers and acronyms in the question. A clause that lacks one is about something else.
fn anchors(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| {
            let acronym = t.chars().count() >= 2 && t.chars().all(|c| c.is_uppercase() || c.is_ascii_digit());
            t.chars().any(|c| c.is_ascii_digit()) || acronym
        })
        .map(str::to_lowercase)
        .collect()
}

const fn at_least(part: usize, whole: usize, (num, den): (usize, usize)) -> bool {
    part * den >= whole * num
}

fn best_match<'s>(state: &'s TenderState, question: &str) -> Option<(&'s Requirement, Confidence)> {
    let wanted = content_words(question);
    let anchors = anchors(question);
    if wanted.is_empty() {
        return None;
    }
    let mut scored: Vec<(&Requirement, usize)> = state
        .requirements
        .values()
        .filter(|req| req.is_live())
        .filter_map(|req| {
            let quote_words = words(req.quote.as_str());
            if !anchors.iter().all(|a| quote_words.contains(a)) {
                return None;
            }
            let have = content_words(req.quote.as_str());
            let shared = wanted.iter().filter(|w| have.binary_search(w).is_ok()).count();
            (shared > 0 && at_least(shared, wanted.len(), MATCH_MIN)).then_some((req, shared))
        })
        .collect();
    scored.sort_by(|(a, sa), (b, sb)| sb.cmp(sa).then(a.page.cmp(&b.page)).then(a.req_id.cmp(&b.req_id)));
    let (best, shared) = *scored.first()?;
    let tied = scored.get(1).is_some_and(|(_, next)| *next == shared);
    let confidence = if tied {
        Confidence::Low
    } else if at_least(shared, wanted.len(), HIGH_MIN) {
        Confidence::High
    } else if at_least(shared, wanted.len(), MEDIUM_MIN) {
        Confidence::Medium
    } else {
        Confidence::Low
    };
    Some((best, confidence))
}
