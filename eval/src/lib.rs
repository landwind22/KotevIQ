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

use std::path::Path;

use kotev_app::ports::TextGenerator;
use serde::Serialize;
use thiserror::Error;

use crate::golden::{GoldenError, Set};
use crate::run::RunError;
use crate::score::{
    MAX_CONFIDENT_WRONG_MET, MIN_CORRECT_ANSWERS, MIN_DECOYS_NOT_FOUND, MIN_MANDATORY_RECALL, Scores, Target,
    TenderScore,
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
    /// Every target any tender missed.
    pub failed: Vec<Target>,
    pub passed: bool,
}

/// Reads the golden tenders of `set` in `dir`, runs each through the engine and scores it.
pub fn evaluate(dir: &Path, set: Set, model: Option<&dyn TextGenerator>) -> Result<Report, EvalError> {
    let tenders = golden::load_set(dir, set)?;
    if tenders.is_empty() {
        return Err(EvalError::EmptySet);
    }
    let mut scored = Vec::new();
    for tender in &tenders {
        let observed =
            run::run_tender(tender, model).map_err(|error| EvalError::Run { tender: tender.id.clone(), error })?;
        scored.push(score::score(tender, &observed));
    }
    let mut failed: Vec<Target> = scored.iter().flat_map(|t| t.failed.iter().copied()).collect();
    failed.sort();
    failed.dedup();
    Ok(Report {
        set: match set {
            Set::Smoke => "smoke",
            Set::Full => "full",
        },
        targets: TARGETS,
        overall: Scores::sum(scored.iter().map(|t| &t.scores)),
        passed: failed.is_empty(),
        failed,
        tenders: scored,
    })
}
