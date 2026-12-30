//! The two ways the app learns from past bids (ADR-0077). Submission quality looks at our own work, whoever won
//! (FR-108). The winning history looks at who won, and why (FR-109). Both count what this PC keeps. Nothing leaves it,
//! and no model is trained on it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;

use kotev_app::AppError;
use kotev_app::ports::{ReadinessCalculator as _, WorkPackStore as _};
use kotev_domain::DomainError;
use kotev_domain::event::{EventBody, OutcomeRecorded};
use kotev_domain::fold::Fold;
use kotev_domain::ids::WorkpackId;
use kotev_domain::learning::{LossReason, SubmissionQuality};
use kotev_domain::org::Department;
use kotev_domain::readiness::{ScoreLine, ScoreReason, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{DocKind, Outcome, TenderStatus};
use kotev_domain::time::UtcMillis;
use kotev_readiness::Rail;
use kotev_readiness::quality::{QualityLearning, learn_quality, submission_quality};
use kotev_readiness::winning::{BidProfile, DecidedBid, Seen, WinningHistory, winning_history};
use kotev_store::{SuccessLogEntry, TenderOutcome};
use sha2::{Digest as _, Sha256};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::owners::owned_sections;

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const CONFLICT: CommandError = CommandError::new(ErrorCode::Conflict);

/// A bid from before the app was in use, as somebody enters it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastTender {
    /// The entry that this one replaces, with every field of it.
    pub corrects: Option<WorkpackId>,
    pub title: String,
    pub outcome: TenderOutcome,
    pub buyer: Option<String>,
    pub contract_value_band: Option<String>,
    pub lost_because: Option<LossReason>,
    pub debrief: String,
}

const fn archived_as(outcome: Outcome) -> Option<TenderOutcome> {
    match outcome {
        Outcome::Won => Some(TenderOutcome::Won),
        Outcome::Lost => Some(TenderOutcome::Lost),
        Outcome::Withdrawn => Some(TenderOutcome::Withdrawn),
        Outcome::NoBid => Some(TenderOutcome::NoBid),
        Outcome::NoDecision => None,
    }
}

/// The reason as the archive holds it, and as the window names it.
pub(crate) fn reason_code(reason: LossReason) -> Option<String> {
    serde_json::to_value(reason).ok()?.as_str().map(str::to_owned)
}

/// Words that somebody typed before there was a list are counted together.
fn reason_of(code: &str) -> LossReason {
    serde_json::from_value(code.into()).unwrap_or(LossReason::Other)
}

fn decided(entry: SuccessLogEntry) -> Option<DecidedBid> {
    let won = match entry.outcome {
        TenderOutcome::Won => true,
        TenderOutcome::Lost => false,
        TenderOutcome::Withdrawn | TenderOutcome::NoBid => return None,
    };
    let seen = entry.pack_loaded_at.map(|_| Seen {
        score_bp: entry.score_bps,
        open_gates: entry.gate_blocks_at_submit,
        overrides: entry.override_count,
        addenda: entry.addendum_count,
        deadline_changes: entry.deadline_revision_count,
    });
    let profile =
        BidProfile { buyer: entry.buyer, country: entry.jurisdiction, value: entry.contract_value_band, seen };
    let lost_because = entry.loss_reason_code.as_deref().map(reason_of);
    Some(DecidedBid { won, profile, lost_because, debrief: entry.debrief })
}

/// A line from the history, with what the Authority typed into the one before.
fn with_what_was_typed(line: SuccessLogEntry, kept: &SuccessLogEntry) -> SuccessLogEntry {
    // An outcome from before the list of reasons names none, and then the words typed that day stay.
    let typed_reason = kept.loss_reason_code.clone().filter(|_| kept.outcome == line.outcome);
    SuccessLogEntry {
        debrief: kept.debrief.clone(),
        baseline_hours: kept.baseline_hours,
        actual_hours: kept.actual_hours,
        contract_value_band: kept.contract_value_band.clone(),
        currency: kept.currency.clone(),
        loss_reason_code: line.loss_reason_code.clone().or(typed_reason),
        ..line
    }
}

/// A tender, and what its last release left of it.
struct History {
    state: TenderState,
    released: Option<TenderState>,
}

impl History {
    /// How the bid scores: on the day of its release, for as long as the release is what the buyer has.
    fn readiness(&self, now: UtcMillis) -> TenderReadiness {
        let status = self.state.tender.as_ref().map(|tender| tender.status);
        let is_out = matches!(status, Some(TenderStatus::Approved | TenderStatus::Submitted | TenderStatus::Closed));
        match self.released.as_ref().filter(|_| is_out).and_then(|r| Some((r, r.approvals.last()?.approved_at))) {
            Some((released, at)) => Rail.compute(released, at),
            None => Rail.compute(&self.state, now),
        }
    }
}

impl App {
    /// How the bid scored on the day of the release that the buyer has.
    pub(crate) fn readiness_of_release(&self, tender_id: WorkpackId) -> Result<TenderReadiness, CommandError> {
        Ok(self.history(tender_id)?.readiness(self.clock.now()))
    }

    fn history(&self, tender_id: WorkpackId) -> Result<History, AppError> {
        let events = self.store.events(tender_id)?;
        let fold = Fold::of(&events);
        Ok(History { released: fold.as_released(&events), state: fold.state })
    }

    /// Closes the tender for good, and keeps its line in the archive with what the Authority adds to it.
    pub(crate) fn close_tender(
        &self,
        tender_id: WorkpackId,
        outcome: OutcomeRecorded,
        typed: impl FnOnce(SuccessLogEntry) -> SuccessLogEntry,
    ) -> Result<SuccessLogEntry, AppError> {
        // The pass that runs every minute writes a line without the words that somebody typed here.
        let _turn = self.archive.lock().unwrap_or_else(PoisonError::into_inner);
        let archived = archived_as(outcome.outcome).ok_or(DomainError::WrongTenderState)?;
        let _ = self.execute(tender_id, EventBody::OutcomeRecorded(outcome))?;
        let entry = typed(self.closed_bid(tender_id, &self.history(tender_id)?, archived)?);
        self.store.record_success_log(&entry)?;
        Ok(entry)
    }

    /// What the archive keeps of a closed bid. The debrief and the hours are the Authority's to add.
    fn closed_bid(
        &self,
        tender_id: WorkpackId,
        history: &History,
        outcome: TenderOutcome,
    ) -> Result<SuccessLogEntry, AppError> {
        let state = &history.state;
        let tender = state.tender.as_ref().ok_or(DomainError::NoTender)?;
        // A closed tender without a release counts as it stood that day, whenever the line is written.
        let at = tender.closed_at.unwrap_or_else(|| self.clock.now());
        let rail = history.readiness(at);
        let mut scores: BTreeMap<Department, Option<u16>> = BTreeMap::new();
        for section in &rail.sections {
            if let Some(owned) = state.sections.get(&section.section_id) {
                scores.insert(owned.department, section.score.all.basis_points());
            }
        }
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let by_reason = |line: &&ScoreLine| line.reason == ScoreReason::MetByAuthorityReason;
        Ok(SuccessLogEntry {
            tender_id,
            title: tender.title.as_str().to_owned(),
            outcome,
            score_bps: rail.score.all.basis_points(),
            debrief: String::new(),
            pack_loaded_at: Some(tender.created_at),
            first_draft_at: state.sections.values().flat_map(|s| s.versions.iter().map(|v| v.created_at)).min(),
            go_reached_at: self.store.first_go_at(tender_id)?,
            approved_at: state.approvals.iter().map(|a| a.approved_at).max(),
            submitted_at: tender.submitted_at,
            baseline_hours: 0,
            actual_hours: 0,
            recorded_at: at,
            buyer: tender.buyer.clone(),
            jurisdiction: tender.jurisdiction.clone(),
            contract_value_band: None,
            currency: None,
            loss_reason_code: tender.lost_because.and_then(reason_code),
            addendum_count: count(
                state.documents.values().filter(|d| matches!(d.kind, DocKind::Addendum { .. })).count(),
            ),
            deadline_revision_count: count(state.deadline_changes.len()),
            override_count: count(rail.sections.iter().flat_map(|s| &s.lines).filter(by_reason).count()),
            gate_blocks_at_submit: rail.sections.iter().map(|s| s.gate_open).sum(),
            dept_scores_json: serde_json::to_string(&scores).ok(),
        })
    }

    /// Keeps what a tender teaches before the tender is deleted: what its last release was weak in, and how it ended.
    /// While this PC holds the tender, its line in the archive says what the history says.
    pub(crate) fn keep_what_teaches(&self, tender_id: WorkpackId) -> Result<(), CommandError> {
        let actor = self.actor()?;
        // Read with the lock held, so that nobody closes the tender between the reading and the writing.
        let _turn = self.archive.lock().unwrap_or_else(PoisonError::into_inner);
        let history = self.history(tender_id)?;
        let state = &history.state;
        let Some(tender) = state.tender.as_ref().filter(|tender| tender.status != TenderStatus::Shredded) else {
            return Ok(());
        };
        let mut quality = history.released.as_ref().and_then(|released| submission_quality(released, state));
        if let Some(quality) = quality.as_mut().filter(|_| !actor.runs_the_bid()) {
            // C-11: a lead learns from the own department alone.
            let own: BTreeSet<_> = owned_sections(state, actor.key_id).map(|s| s.department).collect();
            quality.departments.retain(|department, _| own.contains(department));
        }
        // A sync can put another event before a release, or before the one that closed the tender. Then there is none.
        match quality.filter(|quality| !quality.departments.is_empty()) {
            Some(quality) => self.store.keep_submission_quality(&quality)?,
            None => self.store.remove_submission_quality(tender_id)?,
        }
        if !actor.runs_the_bid() {
            return Ok(());
        }
        let kept = self.store.success_log(tender_id)?;
        let Some(outcome) = tender.outcome.and_then(archived_as) else {
            return if kept.is_some() { Ok(self.store.remove_success_log(tender_id)?) } else { Ok(()) };
        };
        let mut line = self.closed_bid(tender_id, &history, outcome)?;
        if let Some(kept) = &kept {
            line = with_what_was_typed(line, kept);
        }
        if kept.as_ref() != Some(&line) {
            self.store.record_success_log(&line)?;
        }
        Ok(())
    }

    /// Which weaknesses come back in our submissions, held against this bid (FR-108).
    pub(crate) fn quality_learning(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
    ) -> Result<QualityLearning, CommandError> {
        self.keep_what_teaches(tender_id)?;
        Ok(learn_quality(&self.kept_quality()?, state, &Rail.compute(state, self.clock.now())))
    }

    /// What each release was weak in, as far as this PC may know.
    pub fn kept_quality(&self) -> Result<Vec<SubmissionQuality>, CommandError> {
        Ok(self.store.submission_qualities()?)
    }

    pub fn submission_quality_view(&self, tender_id: WorkpackId) -> Result<QualityLearning, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        self.quality_learning(tender_id, &state)
    }

    /// What the bids that we won and lost have in common, held against this bid (FR-51, FR-109).
    pub fn winning_history_view(&self, tender_id: WorkpackId) -> Result<WinningHistory, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let _ = self.tender(tender_id)?;
        self.keep_what_teaches(tender_id)?;
        let bids: Vec<_> = self.store.success_logs()?.into_iter().filter_map(decided).collect();
        let now = self.closed_bid(tender_id, &self.history(tender_id)?, TenderOutcome::Lost)?;
        let open = decided(now).map_or_default(|bid| bid.profile);
        Ok(winning_history(&bids, &open))
    }

    /// FR-50, FR-109: a bid that was decided before the app was in use, or an entry of one with its mistakes corrected.
    /// Two tenders of one name would be hard to tell apart, so the second one is refused. A tender that the app closed has
    /// its line already.
    pub fn add_past_tender_view(&self, past: PastTender) -> Result<(), CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let title = past.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || !matches!(past.outcome, TenderOutcome::Won | TenderOutcome::Lost) {
            return Err(INVALID);
        }
        let _turn = self.archive.lock().unwrap_or_else(PoisonError::into_inner);
        let log = self.store.success_logs()?;
        let is_entered = |id| log.iter().any(|entry| entry.pack_loaded_at.is_none() && entry.tender_id == id);
        if past.corrects.is_some_and(|id| !is_entered(id)) {
            return Err(NOT_FOUND);
        }
        let has_the_name = |other: &SuccessLogEntry| other.title.to_lowercase() == title.to_lowercase();
        if log.iter().any(|other| Some(other.tender_id) != past.corrects && has_the_name(other)) {
            return Err(CONFLICT);
        }
        let new_id =
            || WorkpackId::from_bytes(Sha256::digest(format!("koteviq past tender\n{}", self.ids.next())).into());
        let typed = |text: Option<String>| text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        self.store.record_success_log(&SuccessLogEntry {
            tender_id: past.corrects.unwrap_or_else(new_id),
            title,
            outcome: past.outcome,
            score_bps: None,
            debrief: past.debrief.trim().to_owned(),
            pack_loaded_at: None,
            first_draft_at: None,
            go_reached_at: None,
            approved_at: None,
            submitted_at: None,
            baseline_hours: 0,
            actual_hours: 0,
            recorded_at: self.clock.now(),
            buyer: typed(past.buyer),
            jurisdiction: None,
            contract_value_band: typed(past.contract_value_band),
            currency: None,
            loss_reason_code: past.lost_because.filter(|_| past.outcome == TenderOutcome::Lost).and_then(reason_code),
            addendum_count: 0,
            deadline_revision_count: 0,
            override_count: 0,
            gate_blocks_at_submit: 0,
            dept_scores_json: None,
        })?;
        Ok(())
    }
}
