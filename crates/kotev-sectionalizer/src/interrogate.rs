//! "How did you address this requirement?" (FR-97, UC-14).
//!
//! The answer has four fields: status, source (clause and page), evidence and confidence. Status
//! comes from tender state and its scoring rule (C-04), never from a model. A free-text question
//! is matched to a requirement by rules: every number and acronym in the question must appear in
//! the requirement, and at least half its content words; below two thirds, the two must also share
//! a phrase. A question that matches nothing is a decoy and gets "not found". So does a question
//! that two look-alike clauses, differing only in their numbers, match equally well: a status
//! read from either would be a guess.
//!
//! A status comes only from the clause the question is about. A question that names another kind
//! of a word it shares with the clause ("a performance bond" against "a bid bond", "an
//! environmental management certificate" against "a quality management certificate") does not
//! match that clause. A match is high confidence only when the clause holds every content word of
//! the question; any other match is low and marked for review.

use std::collections::BTreeSet;

use kotev_domain::ids::{DocId, ReqId};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Confidence, EvidenceRef, PageNo, Requirement, RequirementStatus, Score};
use kotev_domain::time::PlainDate;

use crate::candidates::{DOCUMENT_NOUNS, SUBMIT_VERBS};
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
    "tenders",
    "tenderer",
    "tenderers",
    "bid",
    "bids",
    "bidder",
    "bidders",
    "contractor",
    "contractors",
    "proposal",
    "proposals",
    "submission",
    "submissions",
    "rfp",
    "itt",
    "rfq",
    "itb",
    "requirements",
    "mandatory",
    "currently",
    "current",
    "whether",
    "still",
    "already",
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
/// From this share a match needs no shared phrase.
const STRONG_MIN: (usize, usize) = (2, 3);
/// How far ahead in the clause the second word of a phrase may sit: right after the first, or
/// one word later.
const PHRASE_REACH: usize = 2;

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
    if word.len() > 5
        && let Some(base) = word.strip_suffix("ies")
    {
        return format!("{base}y");
    }
    if word.len() > 6
        && let Some(base) = word.strip_suffix("ing")
    {
        return base.to_owned();
    }
    if word.len() > 5
        && let Some(base) = word.strip_suffix("ed")
        && !base.ends_with('e')
    {
        return base.to_owned();
    }
    if word.len() > 4
        && (word.ends_with("shes")
            || word.ends_with("ches")
            || word.ends_with("xes")
            || word.ends_with("ses")
            || word.ends_with("zes"))
        && let Some(base) = word.strip_suffix("es")
    {
        return base.to_owned();
    }
    match word.strip_suffix('s') {
        Some(stem) if word.len() > 3 && !word.ends_with("ss") => stem.to_owned(),
        _ => word.to_owned(),
    }
}

/// The content words of `text` in reading order, stemmed.
fn content_sequence(text: &str) -> Vec<String> {
    words(text).into_iter().filter(|w| !STOPWORDS.contains(&w.as_str())).map(|w| stem(&w)).collect()
}

/// Every word of `text` in reading order, stemmed: a word that names a kind is read by position.
fn word_sequence(text: &str) -> Vec<String> {
    words(text).iter().map(|w| stem(w)).collect()
}

/// Tenders ask for documents by kind: "bid bond" or "performance bond", "quality management
/// certificate" or "environmental management certificate". The words right before the
/// document's noun name which one.
fn is_document(word: &str) -> bool {
    DOCUMENT_NOUNS.contains(&word) || matches!(word, "security" | "insurance")
}

/// Stopwords that still name a kind of document: "bid bond", "tender security".
const KIND_WORDS: &[&str] = &["bid", "tender"];

/// A count is not a kind: "ten copies" and "how many copies" ask about the same document.
/// Numbers are anchors instead (see [`anchors`]).
const COUNTS: &[&str] = &[
    "many", "much", "few", "several", "more", "less", "least", "most", "one", "two", "three", "four", "five", "six",
    "seven", "eight", "nine", "ten", "eleven", "twelve", "fifteen", "twenty", "thirty", "fifty", "hundred", "thousand",
    "million",
];

fn names_a_kind(word: &str) -> bool {
    (!STOPWORDS.contains(&word) || KIND_WORDS.contains(&word))
        && !COUNTS.contains(&word)
        && !SUBMIT_VERBS.contains(&word)
        && !word.chars().any(|c| c.is_ascii_digit())
}

/// The words that name the kind of `document` wherever it stands in `text`: up to three right
/// before it, back to the first stopword, count, number or verb such as "submit".
fn kinds_of<'t>(text: &'t [String], document: &str) -> BTreeSet<&'t str> {
    let mut kinds = BTreeSet::new();
    for (at, _) in text.iter().enumerate().filter(|(_, word)| *word == document) {
        let before = text.get(..at).unwrap_or_default();
        kinds.extend(before.iter().rev().take(3).take_while(|word| names_a_kind(word)).map(String::as_str));
    }
    kinds
}

/// Whether the question and the clause name different kinds of a document they share: each names
/// a kind the other does not. A clause that names no kind ("a bond") can still answer, and a
/// question that names part of the clause's kind ("a traffic plan" for a "traffic management
/// plan") agrees with it.
fn other_kind(asked: &[String], clause: &[String], shared: &str) -> bool {
    if !is_document(shared) {
        return false;
    }
    let (asked, clause) = (kinds_of(asked, shared), kinds_of(clause, shared));
    !asked.is_subset(&clause) && !clause.is_subset(&asked)
}

/// How many pairs of neighbouring question words the clause holds in the same order with at most
/// one word between them, so "traffic plan" finds "traffic management plan". Words that occur
/// only far apart in the clause are not a shared phrase.
fn shared_phrases(asked: &[String], clause: &[String]) -> usize {
    asked
        .windows(2)
        .filter(|pair| {
            clause.iter().enumerate().any(|(at, word)| {
                *word == pair[0] && clause.iter().skip(at + 1).take(PHRASE_REACH).any(|next| *next == pair[1])
            })
        })
        .count()
}

const IGNORED_FRAMING_ACRONYMS: &[&str] = &["rfp", "itt", "rfq", "itb"];

/// Numbers and acronyms in the question. A clause that lacks one is about something else.
fn anchors(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| {
            let acronym = t.chars().count() >= 2 && t.chars().all(|c| c.is_uppercase() || c.is_ascii_digit());
            t.chars().any(|c| c.is_ascii_digit()) || acronym
        })
        .map(str::to_lowercase)
        .filter(|t| !IGNORED_FRAMING_ACRONYMS.contains(&t.as_str()))
        .collect()
}

const fn at_least(part: usize, whole: usize, (num, den): (usize, usize)) -> bool {
    part * den >= whole * num
}

/// Two clauses that say the same thing about different numbers, such as an ISO 9001 and an ISO
/// 14001 certificate. A question that gives neither number cannot tell them apart.
fn look_alike(a: &Requirement, b: &Requirement) -> bool {
    let wording = |req: &Requirement| {
        let mut wording: Vec<String> = content_sequence(req.quote.as_str())
            .into_iter()
            .filter(|word| !word.chars().any(|c| c.is_ascii_digit()))
            .collect();
        wording.sort();
        wording.dedup();
        wording
    };
    wording(a) == wording(b)
}

/// The clause the question is about, if the rules can tell. A clause qualifies when it holds
/// every anchor and at least half the question's content words, and, below two thirds, at least
/// one shared phrase: a few scattered words such as "provide" and "guarantee" fit many clauses.
/// It never qualifies when it names another kind of a word the question shares with it.
/// Clauses rank by shared words, then by shared phrases. A tie with a look-alike is no match,
/// because a status read from either clause would be a guess. Any other tie goes to the first
/// clause at low confidence, so the answer is marked for review.
fn best_match<'s>(state: &'s TenderState, question: &str) -> Option<(&'s Requirement, Confidence)> {
    let asked = content_sequence(question);
    let mut wanted = asked.clone();
    wanted.sort();
    wanted.dedup();
    let anchors = anchors(question);
    if wanted.is_empty() {
        return None;
    }
    let asked_words = word_sequence(question);
    let mut scored: Vec<(&Requirement, (usize, usize))> = state
        .requirements
        .values()
        .filter(|req| req.is_live())
        .filter_map(|req| {
            let quote_words = words(req.quote.as_str());
            if !anchors.iter().all(|a| quote_words.contains(a)) {
                return None;
            }
            let clause = content_sequence(req.quote.as_str());
            let clause_words = word_sequence(req.quote.as_str());
            if wanted.iter().any(|w| clause.contains(w) && other_kind(&asked_words, &clause_words, w)) {
                return None;
            }
            let shared = wanted.iter().filter(|w| clause.contains(w)).count();
            let phrases = shared_phrases(&asked, &clause);
            let strong = at_least(shared, wanted.len(), STRONG_MIN);
            (at_least(shared, wanted.len(), MATCH_MIN) && (strong || phrases > 0)).then_some((req, (shared, phrases)))
        })
        .collect();
    scored.sort_by(|(a, sa), (b, sb)| sb.cmp(sa).then(a.page.cmp(&b.page)).then(a.req_id.cmp(&b.req_id)));
    let (best, score) = *scored.first()?;
    let mut rivals = scored.iter().skip(1).take_while(|(_, other)| *other == score).peekable();
    let tied = rivals.peek().is_some();
    if rivals.any(|(rival, _)| look_alike(best, rival)) {
        return None;
    }
    let (shared, _) = score;
    // A clause that lacks a word of the question may be about something else.
    let confidence = if !tied && shared == wanted.len() { Confidence::High } else { Confidence::Low };
    Some((best, confidence))
}
