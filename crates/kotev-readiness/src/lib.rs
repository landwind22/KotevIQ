//! The Compliance Rail: weighted readiness per section, the mandatory gate and the Action Bucket.
//!
//! Readiness is computed from tender state alone, on every PC, because the Work Pack server
//! holds only ciphertext. The model never decides that a requirement is met: a "met" claim
//! counts only with unexpired evidence or the Authority's logged reason.

pub mod blind;
pub mod quality;
pub mod winning;

use std::cmp::Reverse;
use std::collections::BTreeMap;

use kotev_app::ports::ReadinessCalculator;
use kotev_domain::ids::{EvidenceId, KeyId, MissingItemId, ReqId, SectionId};
use kotev_domain::readiness::{
    Band, INTERMEDIATE_BP, ItemCounts, ScoreLine, ScoreReason, Scored, SectionReadiness, TenderReadiness,
};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Requirement, RequirementStatus, Score, Section};
use kotev_domain::time::{PlainDate, UtcMillis};
use serde::{Deserialize, Serialize};

/// Why a requirement scores what it does today (FR-42).
pub fn explain(req: &Requirement, today: PlainDate) -> ScoreReason {
    match req.status {
        RequirementStatus::Met if req.override_reason.is_some() => ScoreReason::MetByAuthorityReason,
        RequirementStatus::Met if req.has_valid_evidence(today) => ScoreReason::MetWithEvidence,
        RequirementStatus::Met if !req.needs_document() => ScoreReason::MetWithoutNeedOfEvidence,
        RequirementStatus::Met if req.evidence.is_empty() => ScoreReason::MetWithoutEvidence,
        RequirementStatus::Met => ScoreReason::MetButEvidenceExpired,
        RequirementStatus::PartlyMet if req.is_proven(today) => ScoreReason::PartlyMet,
        RequirementStatus::PartlyMet if req.evidence.is_empty() => ScoreReason::PartlyMetWithoutEvidence,
        RequirementStatus::PartlyMet => ScoreReason::PartlyMetButEvidenceExpired,
        RequirementStatus::NotMet => ScoreReason::NotMet,
        RequirementStatus::NotFound => ScoreReason::NotFound,
        RequirementStatus::Extracted | RequirementStatus::Assigned | RequirementStatus::InProgress => {
            ScoreReason::NotAnsweredYet
        }
    }
}

fn section_readiness(section: &Section, state: &TenderState, today: PlainDate) -> SectionReadiness {
    let mut scored = Scored::default();
    let mut gate_open = 0;
    let mut counts = ItemCounts::default();
    let mut lines = Vec::new();
    // A superseded requirement no longer applies, so it neither scores nor blocks.
    let owned = state.requirements.values().filter(|r| r.section_id == section.section_id && r.is_live());
    for req in owned.filter(|r| r.binds()) {
        if !req.applies() {
            counts.not_applicable += 1;
            continue;
        }
        let score = req.score(today);
        match req.status {
            RequirementStatus::Met => counts.answered += 1,
            RequirementStatus::PartlyMet => counts.partly_answered += 1,
            _ => counts.unanswered += 1,
        }
        if req.needs_document() {
            let shown =
                if req.has_valid_evidence(today) { &mut counts.with_document } else { &mut counts.document_missing };
            *shown += 1;
        }
        let blocks_gate = req.blocks_gate(today);
        scored.add(req.weight, score, req.is_gate());
        gate_open += u32::from(blocks_gate);
        lines.push(ScoreLine {
            req_id: req.req_id,
            weight: req.weight,
            score,
            reason: explain(req, today),
            is_gate: req.is_gate(),
            needs_document: req.needs_document(),
            blocks_gate,
        });
    }
    let band = state.rules.release.band(&scored);
    SectionReadiness { section_id: section.section_id, score: scored, band, gate_open, counts, lines }
}

/// The Compliance Rail calculator.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rail;

impl ReadinessCalculator for Rail {
    fn compute(&self, state: &TenderState, at: UtcMillis) -> TenderReadiness {
        let today = state.today(at);
        let sections: Vec<SectionReadiness> =
            state.sections.values().map(|section| section_readiness(section, state, today)).collect();
        let score = sections.iter().fold(Scored::default(), |total, s| total.merged(s.score));
        let rule = state.rules.release;
        let open_critical = sections.iter().flat_map(|s| &s.lines).filter(|line| line.is_open_critical()).count();
        TenderReadiness {
            score,
            band: rule.band(&score),
            open_critical: u32::try_from(open_critical).unwrap_or(u32::MAX),
            nearly_reached: rule.is_nearly_reached(&score),
            close_call: rule.is_close_call(&score),
            blocked: sections.iter().any(|s| s.gate_open > 0),
            open_doubts: u32::try_from(state.open_doubts().count()).unwrap_or(u32::MAX),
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
    /// A requirement that counts and does not score in full yet.
    UnmetRequirement,
}

/// One thing still to do before the bid is ready (FR-33).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionItem {
    pub req_id: ReqId,
    #[serde(flatten)]
    pub kind: ActionKind,
    /// True when this alone keeps the bid from going out: an open gate, or a critical requirement at zero.
    pub holds_release: bool,
    /// What the score of all requirements gains, in basis points, once this one counts in full. The rule of the bid may
    /// ask for another score, that of the requirements without the gates.
    pub score_impact_bp: u16,
}

fn total_mandatory_weight(state: &TenderState) -> u64 {
    state.requirements.values().filter(|r| r.is_live() && r.counts()).map(|r| u64::from(r.weight.thousandths())).sum()
}

fn marginal_impact_bp(req: &Requirement, today: PlainDate, total_weight: u64) -> u16 {
    if !req.counts() || total_weight == 0 {
        return 0;
    }
    let missing = Score::Full.quarter_points() - req.score(today).quarter_points();
    if missing == 0 {
        return 0;
    }
    let numerator = u128::from(missing) * u128::from(req.weight.thousandths()) * 10_000;
    let denominator = u128::from(total_weight) * u128::from(Score::Full.quarter_points());
    u16::try_from((numerator / denominator).min(10_000)).unwrap_or(10_000)
}

/// The Action Bucket: open missing items and unmet requirements, grouped by the key that owns them.
/// Within an owner, stoppers come first, then the highest score impact. No item has a date of its own, because all of
/// them are due on [`TenderState::due_date`].
pub fn action_bucket(state: &TenderState, today: PlainDate) -> BTreeMap<KeyId, Vec<ActionItem>> {
    let mut bucket: BTreeMap<KeyId, Vec<ActionItem>> = BTreeMap::new();
    let total_weight = total_mandatory_weight(state);
    let holds = |req_id: &ReqId| state.requirements.get(req_id).is_some_and(|r| r.holds_release(today));
    let impact =
        |req_id: &ReqId| state.requirements.get(req_id).map_or(0, |r| marginal_impact_bp(r, today, total_weight));

    for item in state.open_items() {
        bucket.entry(item.owner_key_id).or_default().push(ActionItem {
            req_id: item.req_id,
            kind: ActionKind::MissingDocument { item_id: item.item_id },
            holds_release: holds(&item.req_id),
            score_impact_bp: impact(&item.req_id),
        });
    }
    let has_open_item = |req_id: &ReqId| state.open_items().any(|i| i.req_id == *req_id);
    for req in state.requirements.values().filter(|r| r.is_live() && r.counts()) {
        let unmet = req.score(today) != Score::Full;
        let Some(section) = state.sections.get(&req.section_id) else { continue };
        // A requirement with an open missing item is already listed once, as that item.
        if unmet && !has_open_item(&req.req_id) {
            bucket.entry(section.owner_key_id).or_default().push(ActionItem {
                req_id: req.req_id,
                kind: ActionKind::UnmetRequirement,
                holds_release: req.holds_release(today),
                score_impact_bp: marginal_impact_bp(req, today, total_weight),
            });
        }
    }
    for items in bucket.values_mut() {
        items.sort_by_key(|i| (!i.holds_release, Reverse(i.score_impact_bp), i.req_id));
    }
    bucket
}

/// Wilson 95% confidence interval for a binomial proportion, returned in basis points `(low, high)`.
pub fn wilson_ci_95_bp(successes: u32, trials: u32) -> (u16, u16) {
    if trials == 0 {
        return (0, 10_000);
    }
    let z = 1.959_963_984_540_054_f64;
    let z2 = z * z;
    let n = f64::from(trials);
    let p = f64::from(successes.min(trials)) / n;
    let denom = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denom;
    let radius = (z / denom) * ((p * (1.0 - p) / n) + (z2 / (4.0 * n * n))).sqrt();
    let to_bp = |v: f64| -> u16 {
        let clamped = (v.clamp(0.0, 1.0) * 10_000.0).round();
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0.0..=10000.0")]
        {
            clamped as u16
        }
    };
    (to_bp(center - radius), to_bp(center + radius))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSample {
    pub computed_at: UtcMillis,
    pub score_bp: u16,
    pub blocked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForecastRisk {
    OnTrack,
    AtRisk,
    InsufficientData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessForecast {
    pub snapshots_used: u32,
    pub velocity_bp_per_day: Option<i32>,
    pub projected_bp_at_deadline: Option<u16>,
    pub estimated_days_to_go: Option<u32>,
    pub risk: ForecastRisk,
}

const MILLIS_PER_DAY_F64: f64 = 86_400_000.0;
const MIN_FORECAST_SNAPSHOTS: usize = 3;
const MIN_FORECAST_SPAN_MS: i64 = 3_600_000;

/// Forecasts readiness velocity and deadline trajectory from persisted tender snapshots.
/// Suppresses velocity when fewer than 3 snapshots or less than 1 hour of history exists.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bounded millisecond spans and clamped basis-point projections"
)]
pub fn forecast_readiness(
    snapshots: &[SnapshotSample],
    current_bp: Option<u16>,
    target_bp: u16,
    is_held: bool,
    deadline_at: Option<UtcMillis>,
    now: UtcMillis,
) -> ReadinessForecast {
    let snapshots_used = u32::try_from(snapshots.len()).unwrap_or(u32::MAX);
    let Some(cur_bp) = current_bp else {
        return ReadinessForecast {
            snapshots_used,
            velocity_bp_per_day: None,
            projected_bp_at_deadline: None,
            estimated_days_to_go: None,
            risk: ForecastRisk::InsufficientData,
        };
    };
    if snapshots.len() < MIN_FORECAST_SNAPSHOTS {
        return ReadinessForecast {
            snapshots_used,
            velocity_bp_per_day: None,
            projected_bp_at_deadline: None,
            estimated_days_to_go: (!is_held && cur_bp >= target_bp).then_some(0),
            risk: if !is_held && cur_bp >= target_bp { ForecastRisk::OnTrack } else { ForecastRisk::InsufficientData },
        };
    }
    let t0 = snapshots[0].computed_at.get();
    let span_ms = snapshots.last().map_or(0, |s| s.computed_at.get().saturating_sub(t0));
    if span_ms < MIN_FORECAST_SPAN_MS {
        return ReadinessForecast {
            snapshots_used,
            velocity_bp_per_day: None,
            projected_bp_at_deadline: None,
            estimated_days_to_go: (!is_held && cur_bp >= target_bp).then_some(0),
            risk: if !is_held && cur_bp >= target_bp { ForecastRisk::OnTrack } else { ForecastRisk::InsufficientData },
        };
    }
    let n = snapshots.len() as f64;
    let xs: Vec<f64> = snapshots.iter().map(|s| (s.computed_at.get() - t0) as f64 / MILLIS_PER_DAY_F64).collect();
    let ys: Vec<f64> = snapshots.iter().map(|s| f64::from(s.score_bp)).collect();
    let mean_x = xs.iter().sum::<f64>() / n;
    let mean_y = ys.iter().sum::<f64>() / n;
    let mut num = 0.0;
    let mut den = 0.0;
    for (x, y) in xs.iter().zip(&ys) {
        let dx = x - mean_x;
        num += dx * (y - mean_y);
        den += dx * dx;
    }
    // The first and the last snapshot are an hour apart or more, so this is never a division by zero.
    let slope = num / den;
    let velocity_bp_per_day = slope.round().clamp(-10_000.0, 10_000.0) as i32;
    let remaining_bp = target_bp.saturating_sub(cur_bp);
    let estimated_days_to_go = if remaining_bp == 0 {
        // The score has nothing left to climb, and no score says when what holds the bid is closed.
        (!is_held).then_some(0)
    } else if slope > 1.0 {
        Some((f64::from(remaining_bp) / slope).ceil().clamp(0.0, 3_650.0) as u32)
    } else {
        None
    };
    let projected_bp_at_deadline = deadline_at.map(|dl| {
        let days_left = ((dl.get() - now.get()) as f64 / MILLIS_PER_DAY_F64).max(0.0);
        (f64::from(cur_bp) + slope * days_left).round().clamp(0.0, 10_000.0) as u16
    });
    let risk = if !is_held && (cur_bp >= target_bp || projected_bp_at_deadline.is_some_and(|p| p >= target_bp)) {
        ForecastRisk::OnTrack
    } else {
        ForecastRisk::AtRisk
    };
    ReadinessForecast {
        snapshots_used,
        velocity_bp_per_day: Some(velocity_bp_per_day),
        projected_bp_at_deadline,
        estimated_days_to_go,
        risk,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpiringEvidenceAlert {
    pub req_id: ReqId,
    pub section_id: SectionId,
    pub evidence_id: EvidenceId,
    pub expires_on: PlainDate,
    pub days_remaining: i32,
    pub blocks_gate: bool,
    pub expires_before_deadline: bool,
}

/// Lists attached evidence expiring within `horizon_days` or before the confirmed deadline.
pub fn expiring_evidence(state: &TenderState, today: PlainDate, horizon_days: i32) -> Vec<ExpiringEvidenceAlert> {
    let deadline_date = state.due_date();
    let mut alerts = Vec::new();
    for req in state.requirements.values().filter(|r| r.asks_for_document()) {
        for ev in &req.evidence {
            let Some(exp) = ev.expires_on else { continue };
            let days_remaining = today.until(exp).map_or(0, |span| span.get_days());
            let expires_before_deadline = deadline_date.is_some_and(|dl| exp < dl);
            if days_remaining <= horizon_days || expires_before_deadline {
                alerts.push(ExpiringEvidenceAlert {
                    req_id: req.req_id,
                    section_id: req.section_id,
                    evidence_id: ev.evidence_id,
                    expires_on: exp,
                    days_remaining,
                    blocks_gate: req.is_gate(),
                    expires_before_deadline,
                });
            }
        }
    }
    alerts.sort_by_key(|a| (!a.blocks_gate, a.days_remaining, a.req_id, a.evidence_id));
    alerts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoricalOutcomeSample {
    pub score_bps: Option<u16>,
    pub won: bool,
    pub decided: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisoryDimensionStatus {
    Strong,
    Caution,
    Critical,
    InsufficientData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisoryDimensionCode {
    GateCompliance,
    ReadinessScore,
    ScheduleMargin,
    EvidenceFreshness,
    HistoricalWinRate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidAdvisoryDimension {
    pub code: AdvisoryDimensionCode,
    pub status: AdvisoryDimensionStatus,
    pub value_bp: Option<u16>,
    pub detail_count: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BidRecommendation {
    GoBid,
    ConditionalBid,
    NoBidWatch,
    InsufficientEvidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterfactualLift {
    pub req_id: ReqId,
    pub blocks_gate: bool,
    pub score_impact_bp: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidAdvisory {
    pub recommendation: BidRecommendation,
    pub open_gate_count: u32,
    pub current_bp: Option<u16>,
    pub days_to_deadline: Option<i32>,
    pub expiring_evidence_count: u32,
    pub historical_sample_size: u32,
    pub historical_win_rate_bp: Option<u16>,
    pub historical_win_ci_low_bp: Option<u16>,
    pub historical_win_ci_high_bp: Option<u16>,
    pub dimensions: Vec<BidAdvisoryDimension>,
    pub counterfactuals: Vec<CounterfactualLift>,
}

const MIN_HISTORICAL_COHORT: u32 = 5;

fn historical_win_cohort(
    history: &[HistoricalOutcomeSample],
) -> (u32, Option<u16>, Option<u16>, Option<u16>, AdvisoryDimensionStatus) {
    let decided: Vec<&HistoricalOutcomeSample> = history.iter().filter(|h| h.decided).collect();
    let sample_size = u32::try_from(decided.len()).unwrap_or(u32::MAX);
    if sample_size < MIN_HISTORICAL_COHORT {
        return (sample_size, None, None, None, AdvisoryDimensionStatus::InsufficientData);
    }
    let wins = u32::try_from(decided.iter().filter(|h| h.won).count()).unwrap_or(u32::MAX);
    let rate_bp = u16::try_from((u64::from(wins) * 10_000) / u64::from(sample_size)).unwrap_or(10_000);
    let (lo, hi) = wilson_ci_95_bp(wins, sample_size);
    let status = if rate_bp >= 5_000 {
        AdvisoryDimensionStatus::Strong
    } else if rate_bp >= 2_500 {
        AdvisoryDimensionStatus::Caution
    } else {
        AdvisoryDimensionStatus::Critical
    };
    (sample_size, Some(rate_bp), Some(lo), Some(hi), status)
}

/// Deterministic 5-dimension EPC Bid / No-Bid advisory with small-sample suppression (`n < 5`)
/// and explicit counterfactual requirement triggers.
pub fn bid_advisory(
    state: &TenderState,
    readiness: &TenderReadiness,
    history: &[HistoricalOutcomeSample],
    now: UtcMillis,
) -> BidAdvisory {
    let today = state.today(now);
    let open_gate_count: u32 = readiness.sections.iter().map(|s| s.gate_open).sum();
    let current_bp = readiness.score.all.basis_points();
    let days_to_deadline = state
        .tender
        .as_ref()
        .and_then(|t| t.confirmed.as_ref())
        .map(|c| i32::try_from((c.deadline.at.get() - now.get()) / 86_400_000).unwrap_or(0));
    let expiring = expiring_evidence(state, today, 30);
    let expiring_count = u32::try_from(expiring.len()).unwrap_or(u32::MAX);
    let (sample_size, hist_rate, ci_low, ci_high, hist_status) = historical_win_cohort(history);

    let gate_status =
        if open_gate_count == 0 { AdvisoryDimensionStatus::Strong } else { AdvisoryDimensionStatus::Critical };
    let score_status = match (current_bp, readiness.band) {
        (Some(_), Some(Band::Go)) => AdvisoryDimensionStatus::Strong,
        (Some(_), Some(Band::Intermediate)) => AdvisoryDimensionStatus::Caution,
        (Some(_), Some(Band::NoGo)) => AdvisoryDimensionStatus::Critical,
        _ => AdvisoryDimensionStatus::InsufficientData,
    };
    let schedule_status = match days_to_deadline {
        None => AdvisoryDimensionStatus::InsufficientData,
        Some(d) if d >= 14 => AdvisoryDimensionStatus::Strong,
        Some(d) if d >= 5 => AdvisoryDimensionStatus::Caution,
        Some(_) => AdvisoryDimensionStatus::Critical,
    };
    let freshness_status = if expiring_count == 0 {
        AdvisoryDimensionStatus::Strong
    } else if expiring.iter().any(|e| e.blocks_gate || e.days_remaining <= 0) {
        AdvisoryDimensionStatus::Critical
    } else {
        AdvisoryDimensionStatus::Caution
    };

    let dimensions = vec![
        BidAdvisoryDimension {
            code: AdvisoryDimensionCode::GateCompliance,
            status: gate_status,
            value_bp: None,
            detail_count: i32::try_from(open_gate_count).unwrap_or(i32::MAX),
        },
        BidAdvisoryDimension {
            code: AdvisoryDimensionCode::ReadinessScore,
            status: score_status,
            value_bp: state.rules.release.deciding(&readiness.score).basis_points(),
            detail_count: i32::from(state.rules.release.threshold().get()),
        },
        BidAdvisoryDimension {
            code: AdvisoryDimensionCode::ScheduleMargin,
            status: schedule_status,
            value_bp: None,
            detail_count: days_to_deadline.unwrap_or(0),
        },
        BidAdvisoryDimension {
            code: AdvisoryDimensionCode::EvidenceFreshness,
            status: freshness_status,
            value_bp: None,
            detail_count: i32::try_from(expiring_count).unwrap_or(i32::MAX),
        },
        BidAdvisoryDimension {
            code: AdvisoryDimensionCode::HistoricalWinRate,
            status: hist_status,
            value_bp: hist_rate,
            detail_count: i32::try_from(sample_size).unwrap_or(i32::MAX),
        },
    ];

    let total_weight = total_mandatory_weight(state);
    let mut counterfactuals: Vec<CounterfactualLift> = state
        .requirements
        .values()
        .filter(|r| r.is_live() && r.counts() && r.score(today) != Score::Full)
        .map(|r| CounterfactualLift {
            req_id: r.req_id,
            blocks_gate: r.blocks_gate(today),
            score_impact_bp: marginal_impact_bp(r, today, total_weight),
        })
        .collect();
    counterfactuals.sort_by_key(|c| (!c.blocks_gate, Reverse(c.score_impact_bp), c.req_id));
    counterfactuals.truncate(3);

    // The rule of the bid decides which score that is, as it does for the band.
    let recommendation = match state.rules.release.deciding(&readiness.score).basis_points() {
        None => BidRecommendation::InsufficientEvidence,
        Some(_) if readiness.is_ready() => BidRecommendation::GoBid,
        Some(bp) if bp < INTERMEDIATE_BP && days_to_deadline.is_some_and(|d| d < 5) => BidRecommendation::NoBidWatch,
        Some(_) if open_gate_count > 0 && days_to_deadline.is_some_and(|d| d <= 2) => BidRecommendation::NoBidWatch,
        Some(_) => BidRecommendation::ConditionalBid,
    };

    BidAdvisory {
        recommendation,
        open_gate_count,
        current_bp,
        days_to_deadline,
        expiring_evidence_count: expiring_count,
        historical_sample_size: sample_size,
        historical_win_rate_bp: hist_rate,
        historical_win_ci_low_bp: ci_low,
        historical_win_ci_high_bp: ci_high,
        dimensions,
        counterfactuals,
    }
}
