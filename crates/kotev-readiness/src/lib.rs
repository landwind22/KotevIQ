//! The Compliance Rail: weighted readiness per section, the mandatory gate and the Action Bucket.
//!
//! Readiness is computed from tender state alone, on every PC, because the Work Pack server
//! holds only ciphertext. The model never decides that a requirement is met: a "met" claim
//! counts only with unexpired evidence or the Authority's logged reason.

use std::collections::BTreeMap;

use kotev_app::ports::ReadinessCalculator;
use kotev_domain::ids::{KeyId, MissingItemId, ReqId};
use kotev_domain::readiness::{BandThresholds, ScoreLine, ScoreReason, SectionReadiness, Tally, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Requirement, RequirementStatus, Section};
use kotev_domain::time::{PlainDate, UtcMillis};
use serde::{Deserialize, Serialize};

/// Why a requirement scores what it does today (FR-42).
pub fn explain(req: &Requirement, today: PlainDate) -> ScoreReason {
    match req.status {
        RequirementStatus::Met if req.override_reason.is_some() => ScoreReason::MetByAuthorityReason,
        RequirementStatus::Met if req.has_valid_evidence(today) => ScoreReason::MetWithEvidence,
        RequirementStatus::Met if req.evidence.is_empty() => ScoreReason::MetWithoutEvidence,
        RequirementStatus::Met => ScoreReason::MetButEvidenceExpired,
        RequirementStatus::PartlyMet => ScoreReason::PartlyMet,
        RequirementStatus::NotMet => ScoreReason::NotMet,
        RequirementStatus::NotFound => ScoreReason::NotFound,
        RequirementStatus::Extracted | RequirementStatus::Assigned | RequirementStatus::InProgress => {
            ScoreReason::NotAnsweredYet
        }
    }
}

fn section_readiness(
    section: &Section,
    state: &TenderState,
    bands: BandThresholds,
    today: PlainDate,
) -> SectionReadiness {
    let mut tally = Tally::default();
    let mut gate_open = 0;
    let mut lines = Vec::new();
    // A superseded requirement no longer applies, so it neither scores nor blocks.
    let owned = state.requirements.values().filter(|r| r.section_id == section.section_id && r.is_live());
    for req in owned.filter(|r| r.mandatory || r.pass_fail) {
        let score = req.score(today);
        let blocks_gate = req.blocks_gate(today);
        // Only mandatory requirements enter the weighted average (FR-40).
        if req.mandatory {
            tally.add(req.weight, score);
        }
        gate_open += u32::from(blocks_gate);
        lines.push(ScoreLine {
            req_id: req.req_id,
            weight: req.weight,
            score,
            reason: explain(req, today),
            blocks_gate,
        });
    }
    SectionReadiness { section_id: section.section_id, tally, band: tally.band(bands), gate_open, lines }
}

/// The Compliance Rail calculator.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rail;

impl ReadinessCalculator for Rail {
    fn compute(&self, state: &TenderState, bands: BandThresholds, at: UtcMillis) -> TenderReadiness {
        let today = state.today(at);
        let sections: Vec<SectionReadiness> =
            state.sections.values().map(|section| section_readiness(section, state, bands, today)).collect();
        let tally = sections.iter().fold(Tally::default(), |total, s| total.merged(s.tally));
        TenderReadiness {
            tally,
            band: tally.band(bands),
            blocked: sections.iter().any(|s| s.gate_open > 0),
            sections,
            computed_at: at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionKind {
    /// A document that is still missing. It stays here until the real file is attached.
    MissingDocument { item_id: MissingItemId },
    /// A mandatory or pass/fail requirement that does not score in full yet.
    UnmetRequirement,
}

/// One thing still to do before the bid is ready (FR-33).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionItem {
    pub req_id: ReqId,
    #[serde(flatten)]
    pub kind: ActionKind,
    /// True when this alone can disqualify the bid.
    pub blocks_gate: bool,
    pub due_date: Option<PlainDate>,
}

/// The Action Bucket: open missing items and unmet requirements, grouped by the key that owns them.
/// Within an owner, anything that blocks the gate comes first, then the earliest due date.
pub fn action_bucket(state: &TenderState, today: PlainDate) -> BTreeMap<KeyId, Vec<ActionItem>> {
    let mut bucket: BTreeMap<KeyId, Vec<ActionItem>> = BTreeMap::new();
    let blocks = |req_id: &ReqId| state.requirements.get(req_id).is_some_and(|r| r.blocks_gate(today));

    for item in state.missing_items.values().filter(|i| i.status.is_open()) {
        bucket.entry(item.owner_key_id).or_default().push(ActionItem {
            req_id: item.req_id,
            kind: ActionKind::MissingDocument { item_id: item.item_id },
            blocks_gate: blocks(&item.req_id),
            due_date: item.due_date,
        });
    }
    let has_open_item =
        |req_id: &ReqId| state.missing_items.values().any(|i| i.req_id == *req_id && i.status.is_open());
    for req in state.requirements.values().filter(|r| r.is_live() && (r.mandatory || r.pass_fail)) {
        let unmet = req.score(today) != kotev_domain::tender::Score::Full;
        let Some(section) = state.sections.get(&req.section_id) else { continue };
        // A requirement with an open missing item is already listed once, as that item.
        if unmet && !has_open_item(&req.req_id) {
            bucket.entry(section.owner_key_id).or_default().push(ActionItem {
                req_id: req.req_id,
                kind: ActionKind::UnmetRequirement,
                blocks_gate: req.blocks_gate(today),
                due_date: None,
            });
        }
    }
    for items in bucket.values_mut() {
        items.sort_by_key(|i| (!i.blocks_gate, i.due_date.is_none(), i.due_date, i.req_id));
    }
    bucket
}
