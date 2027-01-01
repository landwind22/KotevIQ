//! Golden tenders and the blind-protocol evaluation harness (plan 9.1).
//!
//! The pilot is judged by a blind protocol: people ask the engine how it addressed each
//! requirement of a tender, including decoys that are not in the tender. This crate turns the
//! protocol's targets into a run that fails when one is missed:
//!
//! - [`golden`] reads golden tenders, strictly, from the format in `eval/README.md`.
//! - [`run`] puts one through the sectionaliser and the domain, the way the product does.
//! - [`score`] defines every score and target as a pure function of the golden tender and what
//!   the engine did.
//!
//! The `kotev-eval` binary runs a set and writes a JSON report. The smoke set runs as a test, so
//! `cargo test -p kotev-eval` fails when the engine regresses.

pub mod golden;
pub mod run;
pub mod score;

use std::collections::BTreeMap;
use std::path::Path;

use kotev_app::ports::{DocumentParser, Embedder, TextGenerator};
use kotev_domain::org::Department;
use serde::Serialize;
use thiserror::Error;

use crate::golden::{GoldenError, Set};
use crate::run::RunError;
use crate::score::{
    CalibrationBucket, DeptConfusion, MAX_CONFIDENT_WRONG_MET, MIN_CORRECT_ANSWERS, MIN_DECOYS_NOT_FOUND,
    MIN_MANDATORY_RECALL, OcrConfidenceTotals, OcrEvalMetrics, Ratio, Scores, StatisticalMetrics, Target, TenderScore,
    compute_department_f1, wilson_ci_95,
};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EvalError {
    #[error(transparent)]
    Golden(#[from] GoldenError),
    #[error("golden tender {tender}: {error}")]
    Run { tender: String, error: RunError },
    #[error("the set holds no golden tender")]
    EmptySet,
}

/// The specification targets, as the report prints them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Targets {
    pub correct_answers_min: (usize, usize),
    pub mandatory_recall_min: (usize, usize),
    pub decoys_not_found_min: (usize, usize),
    pub confident_wrong_met_max: usize,
}

/// The targets in force, from [`score`].
pub const TARGETS: Targets = Targets {
    correct_answers_min: MIN_CORRECT_ANSWERS,
    mandatory_recall_min: MIN_MANDATORY_RECALL,
    decoys_not_found_min: MIN_DECOYS_NOT_FOUND,
    confident_wrong_met_max: MAX_CONFIDENT_WRONG_MET,
};

/// One run over a set of golden tenders.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub set: &'static str,
    pub targets: Targets,
    pub tenders: Vec<TenderScore>,
    /// Every tender's numbers added together, for reading. The targets gate each tender.
    pub overall: Scores,
    /// Aggregate Wilson 95% confidence intervals, calibration (Brier/ECE), and macro-F1.
    pub overall_statistics: StatisticalMetrics,
    /// Aggregate OCR, critical-field, look-alike catch, and table-row metrics when applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overall_ocr: Option<OcrEvalMetrics>,
    /// Every target any tender missed.
    pub failed: Vec<Target>,
    pub passed: bool,
}

/// Optional adapters and caching controls for [`evaluate_with_config`].
#[derive(Clone, Copy, Default)]
pub struct EvalConfig<'a> {
    pub model: Option<&'a dyn TextGenerator>,
    pub embedder: Option<&'a dyn Embedder>,
    pub parser: Option<&'a dyn DocumentParser>,
    pub use_embed_cache: bool,
}

impl std::fmt::Debug for EvalConfig<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EvalConfig")
            .field("has_model", &self.model.is_some())
            .field("has_embedder", &self.embedder.is_some())
            .field("has_parser", &self.parser.is_some())
            .field("use_embed_cache", &self.use_embed_cache)
            .finish()
    }
}

/// Reads the golden tenders of `set` in `dir`, runs each through the engine and scores it.
pub fn evaluate(dir: &Path, set: Set, model: Option<&dyn TextGenerator>) -> Result<Report, EvalError> {
    evaluate_with_config(dir, set, EvalConfig { model, use_embed_cache: true, ..EvalConfig::default() })
}

/// Reads the golden tenders of `set` in `dir`, runs each with an optional local embedder and scores it.
pub fn evaluate_with_embedder(
    dir: &Path,
    set: Set,
    model: Option<&dyn TextGenerator>,
    embedder: Option<&dyn Embedder>,
) -> Result<Report, EvalError> {
    evaluate_with_config(dir, set, EvalConfig { model, embedder, use_embed_cache: true, ..EvalConfig::default() })
}

/// Reads the golden tenders of `set` in `dir` with explicit control over per-tender clause-embedding caching.
pub fn evaluate_with_options(
    dir: &Path,
    set: Set,
    model: Option<&dyn TextGenerator>,
    embedder: Option<&dyn Embedder>,
    use_embed_cache: bool,
) -> Result<Report, EvalError> {
    evaluate_with_config(dir, set, EvalConfig { model, embedder, use_embed_cache, ..EvalConfig::default() })
}

/// Reads the golden tenders of `set` in `dir` using optional model, embedder, and worker parser adapters.
pub fn evaluate_with_config(dir: &Path, set: Set, config: EvalConfig<'_>) -> Result<Report, EvalError> {
    let tenders = golden::load_set_with_parser(dir, set, config.parser)?;
    if tenders.is_empty() {
        return Err(EvalError::EmptySet);
    }
    let mut scored = Vec::new();
    for tender in &tenders {
        let observed = run::run_tender_with_options(tender, config.model, config.embedder, config.use_embed_cache)
            .map_err(|error| EvalError::Run { tender: tender.id.clone(), error })?;
        scored.push(score::score(tender, &observed));
    }
    let mut failed: Vec<Target> = scored.iter().flat_map(|t| t.failed.iter().copied()).collect();
    failed.sort();
    failed.dedup();
    let overall = Scores::sum(scored.iter().map(|t| &t.scores));
    let mut cal = CalibrationBucket::default();
    let mut dept_counts: BTreeMap<Department, DeptConfusion> = BTreeMap::new();
    for t in &scored {
        cal.merge(t.calibration_bucket);
        for (&dept, &c) in &t.dept_confusion {
            let entry = dept_counts.entry(dept).or_default();
            entry.tp += c.tp;
            entry.fp += c.fp;
            entry.fn_count += c.fn_count;
        }
    }
    let overall_ocr = aggregate_ocr(&scored);
    let (macro_f1_pct, per_department_f1) = compute_department_f1(&dept_counts);
    let overall_statistics = StatisticalMetrics {
        correct_answers_ci95: wilson_ci_95(overall.correct_answers.part, overall.correct_answers.whole),
        mandatory_recall_ci95: wilson_ci_95(overall.mandatory_recall.part, overall.mandatory_recall.whole),
        precision_ci95: wilson_ci_95(overall.precision.part, overall.precision.whole),
        calibration: cal.finalize(),
        macro_f1_pct,
        per_department_f1,
    };
    Ok(Report {
        set: match set {
            Set::Smoke => "smoke",
            Set::Full => "full",
        },
        targets: TARGETS,
        overall,
        overall_statistics,
        overall_ocr,
        passed: failed.is_empty(),
        failed,
        tenders: scored,
    })
}

fn aggregate_ocr(scored: &[TenderScore]) -> Option<OcrEvalMetrics> {
    let mut saw_any = false;
    let mut pages_total = 0_u64;
    let mut pages_ocr = 0usize;
    let mut pages_unreadable = 0_u64;
    let mut conf_totals = OcrConfidenceTotals::default();
    let mut min_conf: Option<u8> = None;
    let (mut cf_part, mut cf_whole) = (0usize, 0usize);
    let (mut lk_part, mut lk_whole) = (0usize, 0usize);
    let (mut tbl_part, mut tbl_whole) = (0usize, 0usize);
    let mut missed_table_checks = Vec::new();
    for t in scored {
        if let Some(ocr) = &t.ocr {
            saw_any = true;
            pages_total += ocr.pages_total;
            pages_ocr += ocr.pages_ocr;
            pages_unreadable += ocr.pages_unreadable;
            conf_totals.merge(t.ocr_confidence_totals);
            if let Some(m) = ocr.min_ocr_confidence {
                min_conf = Some(min_conf.map_or(m, |cur| cur.min(m)));
            }
            cf_part += ocr.critical_fields.part;
            cf_whole += ocr.critical_fields.whole;
            lk_part += ocr.lookalike_corrupted_caught.part;
            lk_whole += ocr.lookalike_corrupted_caught.whole;
            tbl_part += ocr.table_rows.part;
            tbl_whole += ocr.table_rows.whole;
            for id in &ocr.missed_table_checks {
                missed_table_checks.push(format!("{}:{id}", t.tender));
            }
        }
    }
    saw_any.then(|| OcrEvalMetrics {
        pages_total,
        pages_ocr,
        pages_unreadable,
        mean_ocr_confidence: conf_totals.mean(),
        min_ocr_confidence: min_conf,
        critical_fields: Ratio::new(cf_part, cf_whole),
        lookalike_corrupted_caught: Ratio::new(lk_part, lk_whole),
        table_rows: Ratio::new(tbl_part, tbl_whole),
        missed_table_checks,
    })
}
