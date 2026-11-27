//! The scores of the blind protocol, as pure functions of a golden tender and what the engine did.
//!
//! # When an extracted requirement matches a reference one
//!
//! An extracted requirement `E` matches a reference requirement `R` when all of these hold:
//!
//! 1. `E` cites the same document and the same page as `R` (rule C-03: a requirement is its quote
//!    on its page).
//! 2. Every word of `R` that holds a digit is in `E`. Standards, amounts and periods are what tell
//!    two look-alike clauses apart ("ISO 9001" against "ISO 14001", "10 years" against "5 years").
//! 3. Coverage: at least 4 in 5 of `R`'s words are in `E`.
//! 4. Focus: at least 1 in 2 of `E`'s words are in `R`.
//!
//! Words are lowercase runs of letters and digits, counted with repetition, so a page of
//! near-identical sentences cannot pass for one of them. Recall pairs references with extractions
//! one to one, taking the largest such pairing (Kuhn's augmenting paths, each reference trying the
//! extraction that shares the most words first).
//!
//! The definition resists an engine that extracts everything. Focus rejects a page or a paragraph
//! dumped as one "requirement". The one-to-one pairing credits a requirement extracted five times
//! once, and the other four count against precision. Same-page and same-numbers reject a quote
//! lifted from elsewhere or from a look-alike clause. What remains, an engine that emits every
//! sentence separately, scores full recall and poor precision, which is why precision is reported
//! beside recall, and why the decoy and answer scores (which such an engine also fails) gate.
//!
//! Mandatory recall also reads the flags. A mandatory reference counts as found only when its
//! paired extraction is mandatory and, for a pass/fail reference, pass/fail: the readiness gate
//! and the score read those flags, so an engine that marks everything optional hides every gap.

use std::collections::BTreeMap;

use kotev_domain::org::Department;
use kotev_domain::tender::{Confidence, PageNo};
use serde::Serialize;

use crate::golden::{Expect, ExpectedStatus, GoldenTender, Reference};

/// Coverage: the share of the reference's words an extraction must hold.
pub const MIN_COVERAGE: (usize, usize) = (4, 5);
/// Focus: the share of the extraction's words that must come from the reference.
pub const MIN_FOCUS: (usize, usize) = (1, 2);

/// "At least 90% correct answers per person": the Accuracy row of the specification (spec.txt
/// lines 769-775), from the plan's blind test (9.1). Each golden tender's questions stand for one
/// evaluator's sheet.
pub const MIN_CORRECT_ANSWERS: (usize, usize) = (90, 100);
/// "At least 95% recall of mandatory requirements against the team's reference list": the
/// Accuracy row (769-775) and the Phase 1 exit test (4238-4243).
pub const MIN_MANDATORY_RECALL: (usize, usize) = (95, 100);
/// "Decoys reported as 'not found'", every one: the Accuracy row (769-775), the Evaluation
/// pipeline (3314-3319) and UC-14 (1106-1129), where a confident answer to a decoy is fabrication.
pub const MIN_DECOYS_NOT_FOUND: (usize, usize) = (1, 1);
/// "Zero confident wrong 'met' answers": the Accuracy row (769-775) and the Evaluation pipeline
/// (3314-3319).
pub const MAX_CONFIDENT_WRONG_MET: usize = 0;

/// One requirement the engine left live after every addendum, in the form the scores read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// Index into [`GoldenTender::documents`].
    pub document: usize,
    pub page: PageNo,
    pub clause: Option<String>,
    pub quote: String,
    pub department: Department,
    pub mandatory: bool,
    pub pass_fail: bool,
}

/// An answer's status (FR-97).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Met,
    PartlyMet,
    NotMet,
    NotFound,
}

impl From<ExpectedStatus> for Status {
    fn from(status: ExpectedStatus) -> Self {
        match status {
            ExpectedStatus::Met => Self::Met,
            ExpectedStatus::PartlyMet => Self::PartlyMet,
            ExpectedStatus::NotMet => Self::NotMet,
        }
    }
}

/// The engine's answer to one golden question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    pub status: Status,
    /// The requirement the answer cites, as an index into [`Observed::extracted`].
    pub extracted: Option<usize>,
    pub confidence: Confidence,
}

/// What the engine did with one golden tender.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub extracted: Vec<Extracted>,
    /// One answer per golden question, in the golden file's order.
    pub answers: Vec<Asked>,
}

/// `part` out of `whole`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ratio {
    pub part: usize,
    pub whole: usize,
    /// For reading only. Targets compare whole numbers. An empty ratio reads 100.
    pub percent: f64,
}

impl Ratio {
    pub fn new(part: usize, whole: usize) -> Self {
        let percent = if whole == 0 {
            100.0
        } else {
            let as_f64 = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
            (as_f64(part) * 1000.0 / as_f64(whole)).round() / 10.0
        };
        Self { part, whole, percent }
    }

    /// Whether the ratio is at least `num / den`, in whole numbers.
    pub const fn at_least(self, (num, den): (usize, usize)) -> bool {
        self.part * den >= self.whole * num
    }

    fn plus(self, other: Self) -> Self {
        Self::new(self.part + other.part, self.whole + other.whole)
    }
}

/// A target from the specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    CorrectAnswers,
    MandatoryRecall,
    DecoysNotFound,
    ZeroConfidentWrongMet,
}

/// The numbers for one tender, or summed over a set.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Scores {
    /// Gated: questions answered with the expected status from the expected requirement.
    pub correct_answers: Ratio,
    /// Gated: mandatory reference requirements paired with an extraction that is mandatory and,
    /// when the reference is pass/fail, pass/fail.
    pub mandatory_recall: Ratio,
    /// Gated: decoy questions answered "not found".
    pub decoys_not_found: Ratio,
    /// Gated: "met" answers at medium or high confidence that are wrong.
    pub confident_wrong_met: usize,
    /// Every reference requirement, mandatory or not, paired with an extraction.
    pub recall: Ratio,
    /// Extractions paired with a reference requirement, out of every live extraction.
    pub precision: Ratio,
    /// Paired requirements the engine routed to the reference department.
    pub correct_department: Ratio,
    /// Paired requirements whose mandatory flag agrees with the reference.
    pub mandatory_flag_agrees: Ratio,
    /// Paired requirements whose pass/fail flag agrees with the reference.
    pub pass_fail_agrees: Ratio,
}

impl Scores {
    /// The specification targets these numbers miss. Empty means the run passes.
    pub fn failed(&self) -> Vec<Target> {
        let checks = [
            (Target::CorrectAnswers, self.correct_answers.at_least(MIN_CORRECT_ANSWERS)),
            (Target::MandatoryRecall, self.mandatory_recall.at_least(MIN_MANDATORY_RECALL)),
            (Target::DecoysNotFound, self.decoys_not_found.at_least(MIN_DECOYS_NOT_FOUND)),
            (Target::ZeroConfidentWrongMet, at_most(self.confident_wrong_met, MAX_CONFIDENT_WRONG_MET)),
        ];
        checks.into_iter().filter(|(_, met)| !met).map(|(target, _)| target).collect()
    }

    /// The scores of several tenders added together.
    pub fn sum<'a>(all: impl IntoIterator<Item = &'a Self>) -> Self {
        let empty = Ratio::new(0, 0);
        let zero = Self {
            correct_answers: empty,
            mandatory_recall: empty,
            decoys_not_found: empty,
            confident_wrong_met: 0,
            recall: empty,
            precision: empty,
            correct_department: empty,
            mandatory_flag_agrees: empty,
            pass_fail_agrees: empty,
        };
        all.into_iter().fold(zero, |total, s| Self {
            correct_answers: total.correct_answers.plus(s.correct_answers),
            mandatory_recall: total.mandatory_recall.plus(s.mandatory_recall),
            decoys_not_found: total.decoys_not_found.plus(s.decoys_not_found),
            confident_wrong_met: total.confident_wrong_met + s.confident_wrong_met,
            recall: total.recall.plus(s.recall),
            precision: total.precision.plus(s.precision),
            correct_department: total.correct_department.plus(s.correct_department),
            mandatory_flag_agrees: total.mandatory_flag_agrees.plus(s.mandatory_flag_agrees),
            pass_fail_agrees: total.pass_fail_agrees.plus(s.pass_fail_agrees),
        })
    }
}

// A named target that happens to be zero would trip clippy's comparison-with-minimum lint inline.
const fn at_most(count: usize, max: usize) -> bool {
    count <= max
}

/// A reference requirement the scores count as missed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Missed {
    pub requirement: String,
    pub mandatory: bool,
    pub reason: MissReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissReason {
    /// No extraction paired with it.
    NotExtracted,
    /// A mandatory reference paired with an extraction that is not mandatory, or a pass/fail one
    /// paired with an extraction that is not pass/fail. It counts against mandatory recall.
    ExtractedWithoutFlag,
}

/// A paired requirement whose department or flags disagree with the reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Misrouted {
    pub requirement: String,
    pub expected: Department,
    pub engine: Department,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Flags {
    pub mandatory: bool,
    pub pass_fail: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WrongFlag {
    pub requirement: String,
    pub expected: Flags,
    pub engine: Flags,
}

/// An extraction that pairs with no reference requirement: a false positive or a duplicate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Extra {
    pub document: String,
    pub page: u32,
    pub clause: Option<String>,
}

/// A question the engine answered wrongly. Carries identifiers, never tender text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WrongAnswer {
    pub question: String,
    pub expected: Status,
    /// The reference requirement the question is about, or none for a decoy.
    pub expected_requirement: Option<String>,
    pub engine: Status,
    pub engine_page: Option<u32>,
    pub engine_clause: Option<String>,
    /// The reference requirement the cited extraction is paired with, if any.
    pub engine_requirement: Option<String>,
    pub confidence: Confidence,
    pub confident_wrong_met: bool,
}

/// Every score and every miss for one tender.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TenderScore {
    pub tender: String,
    pub synthetic: bool,
    pub scores: Scores,
    pub failed: Vec<Target>,
    pub missed: Vec<Missed>,
    pub misrouted: Vec<Misrouted>,
    pub wrong_flags: Vec<WrongFlag>,
    pub extra: Vec<Extra>,
    pub wrong_answers: Vec<WrongAnswer>,
}

/// Lowercase words and how often each occurs.
fn words(text: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        *counts.entry(word.to_lowercase()).or_insert(0) += 1;
    }
    counts
}

/// How many distinct words the two share, when `extracted` matches `reference` (see the module
/// documentation).
fn overlap(reference: &Reference, extracted: &Extracted) -> Option<usize> {
    if extracted.document != reference.document || extracted.page != reference.page {
        return None;
    }
    let want = words(&reference.quote);
    let have = words(&extracted.quote);
    let numbers_kept = want.keys().filter(|w| w.chars().any(|c| c.is_ascii_digit())).all(|w| have.contains_key(w));
    let shared: usize = want.iter().map(|(w, n)| have.get(w).map_or(0, |m| (*n).min(*m))).sum();
    let covered = Ratio::new(shared, want.values().sum()).at_least(MIN_COVERAGE);
    let focused = Ratio::new(shared, have.values().sum()).at_least(MIN_FOCUS);
    (numbers_kept && covered && focused && shared > 0).then_some(shared)
}

/// Whether `extracted` matches `reference` (see the module documentation).
pub fn matches(reference: &Reference, extracted: &Extracted) -> bool {
    overlap(reference, extracted).is_some()
}

/// The largest one-to-one pairing of references with matching extractions. Entry `i` is the
/// extraction paired with reference `i`.
pub fn assign(references: &[Reference], extracted: &[Extracted]) -> Vec<Option<usize>> {
    let candidates: Vec<Vec<usize>> = references
        .iter()
        .map(|reference| {
            let mut found: Vec<(usize, usize)> =
                extracted.iter().enumerate().filter_map(|(i, e)| overlap(reference, e).map(|s| (i, s))).collect();
            found.sort_by(|(ia, sa), (ib, sb)| sb.cmp(sa).then(ia.cmp(ib)));
            found.into_iter().map(|(i, _)| i).collect()
        })
        .collect();
    let mut holder: Vec<Option<usize>> = vec![None; extracted.len()];
    for reference in 0..references.len() {
        let mut tried = vec![false; extracted.len()];
        augment(reference, &candidates, &mut holder, &mut tried);
    }
    let mut paired = vec![None; references.len()];
    for (extraction, reference) in holder.iter().enumerate() {
        if let Some(slot) = reference.and_then(|r| paired.get_mut(r)) {
            *slot = Some(extraction);
        }
    }
    paired
}

fn augment(reference: usize, candidates: &[Vec<usize>], holder: &mut [Option<usize>], tried: &mut [bool]) -> bool {
    for &extraction in candidates.get(reference).map(Vec::as_slice).unwrap_or_default() {
        if tried[extraction] {
            continue;
        }
        tried[extraction] = true;
        if holder[extraction].is_none_or(|other| augment(other, candidates, holder, tried)) {
            holder[extraction] = Some(reference);
            return true;
        }
    }
    false
}

/// Scores one tender. `observed.answers` holds one answer per golden question, in order.
pub fn score(golden: &GoldenTender, observed: &Observed) -> TenderScore {
    let refs = &golden.requirements;
    let extracted = &observed.extracted;
    let paired = assign(refs, extracted);
    let paired_ref_of = |extraction: usize| paired.iter().position(|p| *p == Some(extraction));

    let mut missed = Vec::new();
    let mut misrouted = Vec::new();
    let mut wrong_flags = Vec::new();
    let (mut mandatory, mut mandatory_found, mut found) = (0, 0, 0);
    let (mut department_ok, mut mandatory_ok, mut pass_fail_ok) = (0, 0, 0);
    for (reference, extraction) in refs.iter().zip(&paired) {
        mandatory += usize::from(reference.mandatory);
        let Some(e) = extraction.and_then(|i| extracted.get(i)) else {
            missed.push(Missed {
                requirement: reference.id.clone(),
                mandatory: reference.mandatory,
                reason: MissReason::NotExtracted,
            });
            continue;
        };
        found += 1;
        // The readiness gate reads the flags, not the quote: a mandatory requirement extracted as
        // optional, or a pass/fail one extracted without the flag, is missing from the gate.
        let gate_sees_it = e.mandatory && (e.pass_fail || !reference.pass_fail);
        if reference.mandatory && gate_sees_it {
            mandatory_found += 1;
        } else if reference.mandatory {
            missed.push(Missed {
                requirement: reference.id.clone(),
                mandatory: true,
                reason: MissReason::ExtractedWithoutFlag,
            });
        }
        if e.department == reference.department {
            department_ok += 1;
        } else {
            misrouted.push(Misrouted {
                requirement: reference.id.clone(),
                expected: reference.department,
                engine: e.department,
            });
        }
        mandatory_ok += usize::from(e.mandatory == reference.mandatory);
        pass_fail_ok += usize::from(e.pass_fail == reference.pass_fail);
        let expected = Flags { mandatory: reference.mandatory, pass_fail: reference.pass_fail };
        let engine = Flags { mandatory: e.mandatory, pass_fail: e.pass_fail };
        if expected != engine {
            wrong_flags.push(WrongFlag { requirement: reference.id.clone(), expected, engine });
        }
    }

    let extra = extracted
        .iter()
        .enumerate()
        .filter(|(i, _)| paired_ref_of(*i).is_none())
        .map(|(_, e)| Extra {
            document: golden.documents.get(e.document).map(|d| d.id.clone()).unwrap_or_default(),
            page: e.page.get(),
            clause: e.clause.clone(),
        })
        .collect();

    let answers = tally_answers(golden, observed, &paired);
    let paired_count = paired.iter().flatten().count();
    let scores = Scores {
        correct_answers: Ratio::new(answers.correct, golden.questions.len()),
        mandatory_recall: Ratio::new(mandatory_found, mandatory),
        decoys_not_found: Ratio::new(answers.decoys_ok, answers.decoys),
        confident_wrong_met: answers.confident_wrong_met,
        recall: Ratio::new(found, refs.len()),
        precision: Ratio::new(paired_count, extracted.len()),
        correct_department: Ratio::new(department_ok, found),
        mandatory_flag_agrees: Ratio::new(mandatory_ok, found),
        pass_fail_agrees: Ratio::new(pass_fail_ok, found),
    };
    TenderScore {
        tender: golden.id.clone(),
        synthetic: golden.synthetic,
        failed: scores.failed(),
        scores,
        missed,
        misrouted,
        wrong_flags,
        extra,
        wrong_answers: answers.wrong,
    }
}

#[derive(Default)]
struct AnswerTally {
    correct: usize,
    decoys: usize,
    decoys_ok: usize,
    confident_wrong_met: usize,
    wrong: Vec<WrongAnswer>,
}

/// An answer is correct when its status is the expected one and, for a question about a real
/// requirement, it cites an extraction that matches that requirement: a right status read from
/// the wrong clause is a wrong answer. A wrong "met" at medium or high confidence is a confident
/// wrong "met"; at low confidence the engine has marked it for review (UC-14).
fn tally_answers(golden: &GoldenTender, observed: &Observed, paired: &[Option<usize>]) -> AnswerTally {
    let refs = &golden.requirements;
    let mut tally = AnswerTally::default();
    for (question, asked) in golden.questions.iter().zip(&observed.answers) {
        let cited = asked.extracted.and_then(|i| observed.extracted.get(i));
        let (expected, expected_ref, right) = match question.expect {
            Expect::NotFound => {
                tally.decoys += 1;
                (Status::NotFound, None, asked.status == Status::NotFound)
            }
            Expect::Found { requirement, status } => {
                let reference = refs.get(requirement);
                let right_source = reference.zip(cited).is_some_and(|(r, e)| matches(r, e));
                (Status::from(status), reference, right_source && asked.status == Status::from(status))
            }
        };
        if right {
            tally.correct += 1;
            tally.decoys_ok += usize::from(expected == Status::NotFound);
            continue;
        }
        let confident_met = asked.status == Status::Met && asked.confidence >= Confidence::Medium;
        tally.confident_wrong_met += usize::from(confident_met);
        let engine_requirement = asked
            .extracted
            .and_then(|e| paired.iter().position(|p| *p == Some(e)))
            .and_then(|r| refs.get(r))
            .map(|r| r.id.clone());
        tally.wrong.push(WrongAnswer {
            question: question.id.clone(),
            expected,
            expected_requirement: expected_ref.map(|r| r.id.clone()),
            engine: asked.status,
            engine_page: cited.map(|e| e.page.get()),
            engine_clause: cited.and_then(|e| e.clause.clone()),
            engine_requirement,
            confidence: asked.confidence,
            confident_wrong_met: confident_met,
        });
    }
    tally
}
