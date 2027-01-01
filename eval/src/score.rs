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
use kotev_domain::readiness::Band;
use kotev_domain::tender::{Confidence, PageNo};
use kotev_sectionalizer::detect_critical_fields;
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
    pub review_reasons: Vec<String>,
}

/// OCR, critical-field, look-alike detection, and Markdown table-fidelity diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OcrEvalMetrics {
    pub pages_total: u64,
    pub pages_ocr: usize,
    pub pages_unreadable: u64,
    pub mean_ocr_confidence: Option<f64>,
    pub min_ocr_confidence: Option<u8>,
    pub critical_fields: Ratio,
    pub lookalike_corrupted_caught: Ratio,
    pub table_rows: Ratio,
    pub missed_table_checks: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct OcrConfidenceTotals {
    pub(crate) sum: u64,
    pub(crate) count: usize,
}

impl OcrConfidenceTotals {
    pub(crate) const fn merge(&mut self, other: Self) {
        self.sum += other.sum;
        self.count += other.count;
    }

    pub(crate) fn mean(self) -> Option<f64> {
        let count = u64::try_from(self.count).ok().filter(|&c| c > 0)?;
        let tenths = (u128::from(self.sum) * 10 + u128::from(count) / 2) / u128::from(count);
        let tenths_u16 = u16::try_from(tenths).ok()?;
        Some(f64::from(tenths_u16) / 10.0)
    }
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

/// Wilson 95% confidence interval for a binomial proportion (in percent, 0.0..=100.0).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ConfidenceInterval {
    pub lower_pct: f64,
    pub upper_pct: f64,
}

/// Computes the Wilson score 95% confidence interval for `part / whole`.
pub fn wilson_ci_95(part: usize, whole: usize) -> ConfidenceInterval {
    if whole == 0 {
        return ConfidenceInterval { lower_pct: 0.0, upper_pct: 100.0 };
    }
    let as_f64 = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
    let n = as_f64(whole);
    let p = as_f64(part.min(whole)) / n;
    let z = 1.959_963_984_540_054_f64;
    let z2 = z * z;
    let denom = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denom;
    let radius = (z / denom) * ((p * (1.0 - p) / n) + (z2 / (4.0 * n * n))).sqrt();
    let round_1dp = |v: f64| (v.clamp(0.0, 1.0) * 1000.0).round() / 10.0;
    ConfidenceInterval { lower_pct: round_1dp(center - radius), upper_pct: round_1dp(center + radius) }
}

const fn confidence_prob(c: Confidence) -> f64 {
    match c {
        Confidence::High => 0.90,
        Confidence::Medium => 0.65,
        Confidence::Low => 0.35,
    }
}

/// Calibration diagnostics over answer confidence buckets (`High = 0.90`, `Medium = 0.65`, `Low = 0.35`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CalibrationMetrics {
    pub brier_score: f64,
    pub ece: f64,
    pub high_accuracy_pct: f64,
    pub medium_accuracy_pct: f64,
    pub low_accuracy_pct: f64,
    pub sample_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DepartmentF1 {
    pub department: Department,
    pub precision_pct: f64,
    pub recall_pct: f64,
    pub f1_pct: f64,
    pub support: usize,
}

/// Statistical rigor report attached to every golden tender and aggregate eval run (AN-12).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatisticalMetrics {
    pub correct_answers_ci95: ConfidenceInterval,
    pub mandatory_recall_ci95: ConfidenceInterval,
    pub precision_ci95: ConfidenceInterval,
    pub calibration: CalibrationMetrics,
    pub macro_f1_pct: f64,
    pub per_department_f1: Vec<DepartmentF1>,
}

/// Cohen's kappa inter-rater agreement between Rail band verdicts and blind human evaluator bands.
pub fn cohens_kappa(pairs: &[(Band, Band)]) -> Option<f64> {
    if pairs.is_empty() {
        return None;
    }
    let idx = |b: Band| match b {
        Band::NoGo => 0usize,
        Band::Intermediate => 1usize,
        Band::Go => 2usize,
    };
    let mut matrix = [[0usize; 3]; 3];
    for &(r, h) in pairs {
        matrix[idx(r)][idx(h)] += 1;
    }
    let n = f64::from(u32::try_from(pairs.len()).unwrap_or(u32::MAX));
    let agree: usize = (0..3).map(|i| matrix[i][i]).sum();
    let po = f64::from(u32::try_from(agree).unwrap_or(u32::MAX)) / n;
    let mut pe = 0.0;
    for i in 0..3 {
        let row_sum: usize = matrix[i].iter().sum();
        let col_sum: usize = (0..3).map(|r| matrix[r][i]).sum();
        pe += (f64::from(u32::try_from(row_sum).unwrap_or(u32::MAX)) / n)
            * (f64::from(u32::try_from(col_sum).unwrap_or(u32::MAX)) / n);
    }
    if (1.0 - pe).abs() < 1e-12 {
        return Some(1.0);
    }
    Some((((po - pe) / (1.0 - pe)) * 1000.0).round() / 1000.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CalibrationBucket {
    pub(crate) high_ok: usize,
    pub(crate) high_n: usize,
    pub(crate) med_ok: usize,
    pub(crate) med_n: usize,
    pub(crate) low_ok: usize,
    pub(crate) low_n: usize,
}

impl CalibrationBucket {
    fn record(&mut self, confidence: Confidence, correct: bool) {
        let ok = usize::from(correct);
        match confidence {
            Confidence::High => {
                self.high_n += 1;
                self.high_ok += ok;
            }
            Confidence::Medium => {
                self.med_n += 1;
                self.med_ok += ok;
            }
            Confidence::Low => {
                self.low_n += 1;
                self.low_ok += ok;
            }
        }
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.high_ok += other.high_ok;
        self.high_n += other.high_n;
        self.med_ok += other.med_ok;
        self.med_n += other.med_n;
        self.low_ok += other.low_ok;
        self.low_n += other.low_n;
    }

    pub(crate) fn finalize(self) -> CalibrationMetrics {
        let total = self.high_n + self.med_n + self.low_n;
        if total == 0 {
            return CalibrationMetrics {
                brier_score: 0.0,
                ece: 0.0,
                high_accuracy_pct: 100.0,
                medium_accuracy_pct: 100.0,
                low_accuracy_pct: 100.0,
                sample_count: 0,
            };
        }
        let as_f = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
        let buckets = [
            (Confidence::High, self.high_ok, self.high_n),
            (Confidence::Medium, self.med_ok, self.med_n),
            (Confidence::Low, self.low_ok, self.low_n),
        ];
        let mut brier_sum = 0.0;
        let mut ece = 0.0;
        for (conf, ok, n) in buckets {
            if n == 0 {
                continue;
            }
            let p = confidence_prob(conf);
            let wrong = n - ok;
            brier_sum += as_f(ok) * (p - 1.0).powi(2) + as_f(wrong) * p.powi(2);
            let acc = as_f(ok) / as_f(n);
            ece += (as_f(n) / as_f(total)) * (acc - p).abs();
        }
        let round4 = |v: f64| (v * 10_000.0).round() / 10_000.0;
        let pct = |ok: usize, n: usize| Ratio::new(ok, n).percent;
        CalibrationMetrics {
            brier_score: round4(brier_sum / as_f(total)),
            ece: round4(ece),
            high_accuracy_pct: pct(self.high_ok, self.high_n),
            medium_accuracy_pct: pct(self.med_ok, self.med_n),
            low_accuracy_pct: pct(self.low_ok, self.low_n),
            sample_count: total,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DeptConfusion {
    pub(crate) tp: usize,
    pub(crate) fp: usize,
    pub(crate) fn_count: usize,
}

const ALL_DEPARTMENTS: [Department; 5] = [
    Department::QaQc,
    Department::Hse,
    Department::Finance,
    Department::CoreTechnical,
    Department::LegalHrNationalContent,
];

pub(crate) fn compute_department_f1(counts: &BTreeMap<Department, DeptConfusion>) -> (f64, Vec<DepartmentF1>) {
    let as_f = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
    let mut rows = Vec::with_capacity(ALL_DEPARTMENTS.len());
    let mut f1_sum = 0.0;
    let mut active = 0usize;
    for dept in ALL_DEPARTMENTS {
        let c = counts.get(&dept).copied().unwrap_or_default();
        let support = c.tp + c.fn_count;
        let prec = if c.tp + c.fp == 0 { 1.0 } else { as_f(c.tp) / as_f(c.tp + c.fp) };
        let rec = if support == 0 { 1.0 } else { as_f(c.tp) / as_f(support) };
        let f1 = if prec + rec == 0.0 { 0.0 } else { 2.0 * prec * rec / (prec + rec) };
        if support > 0 {
            f1_sum += f1;
            active += 1;
        }
        rows.push(DepartmentF1 {
            department: dept,
            precision_pct: (prec * 1000.0).round() / 10.0,
            recall_pct: (rec * 1000.0).round() / 10.0,
            f1_pct: (f1 * 1000.0).round() / 10.0,
            support,
        });
    }
    let macro_f1 = if active == 0 { 100.0 } else { ((f1_sum / as_f(active)) * 1000.0).round() / 10.0 };
    (macro_f1, rows)
}

/// Every score and every miss for one tender.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TenderScore {
    pub tender: String,
    pub synthetic: bool,
    pub scores: Scores,
    pub statistics: StatisticalMetrics,
    pub failed: Vec<Target>,
    pub missed: Vec<Missed>,
    pub misrouted: Vec<Misrouted>,
    pub wrong_flags: Vec<WrongFlag>,
    pub extra: Vec<Extra>,
    pub wrong_answers: Vec<WrongAnswer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ocr: Option<OcrEvalMetrics>,
    #[serde(skip)]
    pub(crate) ocr_confidence_totals: OcrConfidenceTotals,
    #[serde(skip)]
    pub(crate) calibration_bucket: CalibrationBucket,
    #[serde(skip)]
    pub(crate) dept_confusion: BTreeMap<Department, DeptConfusion>,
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
    for &extraction in candidates.get(reference).map_or_default(Vec::as_slice) {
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
    let mut dept_confusion: BTreeMap<Department, DeptConfusion> = BTreeMap::new();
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
            dept_confusion.entry(reference.department).or_default().tp += 1;
        } else {
            dept_confusion.entry(reference.department).or_default().fn_count += 1;
            dept_confusion.entry(e.department).or_default().fp += 1;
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
            document: golden.documents.get(e.document).map_or_default(|d| d.id.clone()),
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
    let (macro_f1_pct, per_department_f1) = compute_department_f1(&dept_confusion);
    let statistics = StatisticalMetrics {
        correct_answers_ci95: wilson_ci_95(scores.correct_answers.part, scores.correct_answers.whole),
        mandatory_recall_ci95: wilson_ci_95(scores.mandatory_recall.part, scores.mandatory_recall.whole),
        precision_ci95: wilson_ci_95(scores.precision.part, scores.precision.whole),
        calibration: answers.calibration.finalize(),
        macro_f1_pct,
        per_department_f1,
    };
    let (ocr, ocr_confidence_totals) = tally_ocr(golden, extracted, &paired);
    TenderScore {
        tender: golden.id.clone(),
        synthetic: golden.synthetic,
        failed: scores.failed(),
        scores,
        statistics,
        missed,
        misrouted,
        wrong_flags,
        extra,
        wrong_answers: answers.wrong,
        ocr,
        ocr_confidence_totals,
        calibration_bucket: answers.calibration,
        dept_confusion,
    }
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fuzzy_words(text: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        let normalized: String = word
            .to_lowercase()
            .chars()
            .map(|c| match c {
                'o' => '0',
                'i' | 'l' => '1',
                other => other,
            })
            .collect();
        *counts.entry(normalized).or_insert(0) += 1;
    }
    counts
}

fn fuzzy_candidate(reference: &Reference, extracted: &[Extracted], already_paired: &[bool]) -> Option<usize> {
    let want = fuzzy_words(&reference.quote);
    let want_total: usize = want.values().sum();
    extracted
        .iter()
        .zip(already_paired)
        .enumerate()
        .filter(|(_, (e, paired))| !**paired && e.document == reference.document && e.page == reference.page)
        .filter_map(|(idx, (e, _))| {
            let have = fuzzy_words(&e.quote);
            let shared: usize = want.iter().map(|(w, n)| have.get(w).map_or(0, |m| (*n).min(*m))).sum();
            let covered = Ratio::new(shared, want_total).at_least(MIN_COVERAGE);
            let focused = Ratio::new(shared, have.values().sum()).at_least(MIN_FOCUS);
            (covered && focused && shared > 0).then_some((shared, idx))
        })
        .max_by_key(|(shared, _)| *shared)
        .map(|(_, idx)| idx)
}

fn count_bounded_occurrences(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0usize;
    let mut offset = 0usize;
    while let Some(rel) = haystack[offset..].find(needle) {
        let start = offset + rel;
        let end = start + needle.len();
        let left_ok = haystack[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let right_ok = haystack[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if left_ok && right_ok {
            count += 1;
            offset = end;
        } else {
            let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
            offset = start + step;
        }
    }
    count
}

fn split_unescaped_pipes(inner: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            if !matches!(ch, '|' | '\\') {
                current.push('\\');
            }
            current.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            cells.push(normalize_ws(&current));
            current.clear();
        } else {
            current.push(ch);
        }
    }
    if escaped {
        current.push('\\');
    }
    cells.push(normalize_ws(&current));
    cells
}

fn has_unescaped_closing_pipe(trimmed: &str) -> bool {
    let Some(before_pipe) = trimmed.strip_suffix('|') else {
        return false;
    };
    let trailing_backslashes = before_pipe.chars().rev().take_while(|&c| c == '\\').count();
    trailing_backslashes.is_multiple_of(2)
}

fn parse_markdown_table_rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if !trimmed.starts_with('|') || !has_unescaped_closing_pipe(trimmed) || trimmed.len() < 3 {
                return None;
            }
            let inner = trimmed.strip_prefix('|')?.strip_suffix('|')?;
            let cells = split_unescaped_pipes(inner);
            let is_divider = !cells.is_empty()
                && cells.iter().all(|c| {
                    c.chars().filter(|&ch| ch == '-').count() >= 3 && c.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
                });
            (!is_divider).then_some(cells)
        })
        .collect()
}

fn tally_ocr(
    golden: &GoldenTender,
    extracted: &[Extracted],
    paired: &[Option<usize>],
) -> (Option<OcrEvalMetrics>, OcrConfidenceTotals) {
    let mut pages_readable = 0_u64;
    let mut pages_ocr = 0usize;
    let mut pages_unreadable = 0_u64;
    let mut conf_totals = OcrConfidenceTotals::default();
    let mut min_conf: Option<u8> = None;
    let mut has_file_doc = false;

    for doc in &golden.documents {
        has_file_doc |= doc.from_file;
        pages_readable += u64::try_from(doc.pages.len()).unwrap_or(u64::MAX);
        pages_unreadable += u64::from(doc.readability.pages_unreadable);
        for page in &doc.pages {
            if page.ocr_used {
                pages_ocr += 1;
                if let Some(conf) = page.ocr_confidence {
                    conf_totals.sum += u64::from(conf);
                    conf_totals.count += 1;
                    min_conf = Some(min_conf.map_or(conf, |cur| cur.min(conf)));
                }
            }
        }
    }
    let pages_total = pages_readable.saturating_add(pages_unreadable);

    if !has_file_doc && pages_ocr == 0 && pages_unreadable == 0 && golden.table_checks.is_empty() {
        return (None, conf_totals);
    }

    let mut already_paired = vec![false; extracted.len()];
    for idx in paired.iter().copied().flatten() {
        if let Some(slot) = already_paired.get_mut(idx) {
            *slot = true;
        }
    }

    let mut fields_expected = 0usize;
    let mut fields_exact = 0usize;
    let mut corrupted = 0usize;
    let mut caught = 0usize;

    for (ref_idx, reference) in golden.requirements.iter().enumerate() {
        let ref_fields = detect_critical_fields(&reference.quote);
        if ref_fields.is_empty() {
            continue;
        }
        let candidate_idx = paired.get(ref_idx).copied().flatten().or_else(|| {
            let idx = fuzzy_candidate(reference, extracted, &already_paired)?;
            if let Some(slot) = already_paired.get_mut(idx) {
                *slot = true;
            }
            Some(idx)
        });
        let candidate = candidate_idx.and_then(|i| extracted.get(i));
        let normalized_quote = candidate.map(|e| normalize_ws(&e.quote));
        let flagged = candidate.is_some_and(|e| {
            e.review_reasons.iter().any(|r| r == "critical_field_lookalike" || r == "low_ocr_confidence")
        });
        let mut remaining: BTreeMap<String, usize> = BTreeMap::new();
        for field in ref_fields {
            fields_expected += 1;
            let expected_val = normalize_ws(&field.value);
            let avail = remaining.entry(expected_val.clone()).or_insert_with(|| {
                normalized_quote.as_deref().map_or(0, |q| count_bounded_occurrences(q, &expected_val))
            });
            if *avail > 0 {
                *avail -= 1;
                fields_exact += 1;
            } else if candidate.is_some() {
                corrupted += 1;
                caught += usize::from(flagged);
            }
        }
    }

    let mut table_ok = 0usize;
    let mut missed_table_checks = Vec::new();
    for check in &golden.table_checks {
        let want: Vec<String> = check.cells.iter().map(|cell| normalize_ws(cell)).collect();
        let found = golden
            .documents
            .get(check.document)
            .and_then(|doc| doc.pages.iter().find(|p| p.number == check.page))
            .is_some_and(|page| parse_markdown_table_rows(&page.text).into_iter().any(|row| row == want));
        if found {
            table_ok += 1;
        } else {
            missed_table_checks.push(check.id.clone());
        }
    }

    let metrics = OcrEvalMetrics {
        pages_total,
        pages_ocr,
        pages_unreadable,
        mean_ocr_confidence: conf_totals.mean(),
        min_ocr_confidence: min_conf,
        critical_fields: Ratio::new(fields_exact, fields_expected),
        lookalike_corrupted_caught: Ratio::new(caught, corrupted),
        table_rows: Ratio::new(table_ok, golden.table_checks.len()),
        missed_table_checks,
    };
    (Some(metrics), conf_totals)
}

#[derive(Default)]
struct AnswerTally {
    correct: usize,
    decoys: usize,
    decoys_ok: usize,
    confident_wrong_met: usize,
    calibration: CalibrationBucket,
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
        tally.calibration.record(asked.confidence, right);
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
