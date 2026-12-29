//! Compliance Rail vocabulary: bands, the release rule and exact score arithmetic (FR-40, FR-41).
//!
//! Scores are summed in whole numbers, weight thousandths times half points, so a tender at
//! exactly 90% is GO on every PC. Floating point would decide that case by rounding error.

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::ids::{ReqId, SectionId};
use crate::tender::{Score, Weight};
use crate::time::UtcMillis;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    NoGo,
    Intermediate,
    Go,
}

/// Where NO-GO ends, in basis points.
pub const INTERMEDIATE_BP: u16 = 6_000;

/// The least score that lets a bid go out, in basis points: 70% to 100% (FR-95).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Threshold(u16);

impl Threshold {
    pub const LEAST_BP: u16 = 7_000;

    pub const fn new(bp: u16) -> Result<Self, DomainError> {
        if Self::LEAST_BP <= bp && bp <= 10_000 { Ok(Self(bp)) } else { Err(DomainError::ReleaseThresholdOutOfRange) }
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for Threshold {
    type Error = DomainError;
    fn try_from(bp: u16) -> Result<Self, Self::Error> {
        Self::new(bp)
    }
}

impl From<Threshold> for u16 {
    fn from(threshold: Threshold) -> Self {
        threshold.0
    }
}

/// When a bid is ready for release. Under either rule every mandatory gate has to be closed as well (FR-41).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "at_least_bp", rename_all = "snake_case")]
pub enum ReleaseRule {
    /// One score over everything that counts, the gates included.
    Overall(Threshold),
    /// The gates stand for themselves, and this is the score of everything else that counts.
    Others(Threshold),
}

impl Default for ReleaseRule {
    /// The client's choice: the gates at 100%, and everything else at 80% or more (ADR-0080).
    fn default() -> Self {
        Self::Others(Threshold(8_000))
    }
}

impl ReleaseRule {
    pub const fn threshold(self) -> Threshold {
        match self {
            Self::Overall(threshold) | Self::Others(threshold) => threshold,
        }
    }

    /// The score that the rule asks for. Where nothing but gates counts, there is only the one over everything.
    pub const fn deciding(self, score: &Scored) -> Tally {
        match self {
            Self::Others(_) if !score.others.is_empty() => score.others,
            _ => score.all,
        }
    }

    /// The band of a score. `None` when nothing was counted: an empty section is not GO.
    pub fn band(self, score: &Scored) -> Option<Band> {
        if score.all.is_empty() {
            return None;
        }
        let reached = match self {
            Self::Overall(threshold) => score.all.reaches(threshold.get()),
            // A section with nothing but gates has no other score to reach.
            Self::Others(threshold) => score.others.is_empty() || score.others.reaches(threshold.get()),
        };
        Some(if reached {
            Band::Go
        } else if self.deciding(score).reaches(INTERMEDIATE_BP) {
            Band::Intermediate
        } else {
            Band::NoGo
        })
    }
}

/// What a section or a tender scored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Scored {
    /// Everything that counts.
    pub all: Tally,
    /// Without the mandatory gates.
    pub others: Tally,
}

impl Scored {
    pub fn add(&mut self, weight: Weight, score: Score, is_gate: bool) {
        self.all.add(weight, score);
        if !is_gate {
            self.others.add(weight, score);
        }
    }

    #[must_use]
    pub fn merged(self, other: Self) -> Self {
        Self { all: self.all.merged(other.all), others: self.others.merged(other.others) }
    }
}

/// A running weighted score: what was earned against what was possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Tally {
    earned: u64,
    possible: u64,
}

impl Tally {
    pub fn add(&mut self, weight: Weight, score: Score) {
        let weight = u64::from(weight.thousandths());
        self.earned = self.earned.saturating_add(weight * score.half_points());
        self.possible = self.possible.saturating_add(weight * Score::Full.half_points());
    }

    #[must_use]
    pub fn merged(self, other: Self) -> Self {
        Self {
            earned: self.earned.saturating_add(other.earned),
            possible: self.possible.saturating_add(other.possible),
        }
    }

    /// True when nothing has been counted, so there is no score to show.
    pub const fn is_empty(self) -> bool {
        self.possible == 0
    }

    /// The score in basis points, rounded down. `None` when nothing was counted.
    pub fn basis_points(self) -> Option<u16> {
        if self.is_empty() {
            return None;
        }
        let bp = u128::from(self.earned) * 10_000 / u128::from(self.possible);
        Some(u16::try_from(bp).unwrap_or(10_000))
    }

    /// Exact, in whole numbers: 90% is 90% on every PC.
    fn reaches(self, bp: u16) -> bool {
        u128::from(self.earned) * 10_000 >= u128::from(bp) * u128::from(self.possible)
    }
}

/// Why a requirement scored what it did (FR-42).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreReason {
    MetWithEvidence,
    MetByAuthorityReason,
    /// Claimed met, but every attached document has expired.
    MetButEvidenceExpired,
    /// Claimed met with nothing attached.
    MetWithoutEvidence,
    PartlyMet,
    NotMet,
    NotFound,
    NotAnsweredYet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreLine {
    pub req_id: ReqId,
    pub weight: Weight,
    pub score: Score,
    pub reason: ScoreReason,
    /// This line is an open mandatory gate, so it blocks the tender.
    pub blocks_gate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionReadiness {
    pub section_id: SectionId,
    pub score: Scored,
    pub band: Option<Band>,
    /// How many mandatory gates in the section are still open.
    pub gate_open: u32,
    pub lines: Vec<ScoreLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenderReadiness {
    pub score: Scored,
    pub band: Option<Band>,
    /// Any open mandatory gate blocks the tender whatever the percentage (FR-41).
    pub blocked: bool,
    /// What somebody called wrong in the AI's work and the Authority has not settled (FR-107).
    pub open_doubts: u32,
    pub sections: Vec<SectionReadiness>,
    pub computed_at: UtcMillis,
}

impl TenderReadiness {
    /// Whether the bid may be released: every gate is closed, every doubt is settled and the score reaches the rule
    /// of the tender.
    pub fn is_ready(&self) -> bool {
        !self.blocked && self.open_doubts == 0 && self.band == Some(Band::Go)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tally(scores: &[(u32, Score)]) -> Tally {
        let mut tally = Tally::default();
        for (weight, score) in scores {
            tally.add(Weight::from_thousandths(*weight).unwrap(), *score);
        }
        tally
    }

    /// `gates` and `others`, each requirement of equal weight.
    fn scored(gates: &[Score], others: &[Score]) -> Scored {
        let mut scored = Scored::default();
        for (scores, is_gate) in [(gates, true), (others, false)] {
            for score in scores {
                scored.add(Weight::from_thousandths(1_000).unwrap(), *score, is_gate);
            }
        }
        scored
    }

    fn some(full: usize, zero: usize) -> Vec<Score> {
        [vec![Score::Full; full], vec![Score::Zero; zero]].concat()
    }

    const OVERALL_90: ReleaseRule = ReleaseRule::Overall(Threshold(9_000));
    const OTHERS_80: ReleaseRule = ReleaseRule::Others(Threshold(8_000));

    #[test]
    fn fr_40_readiness_is_the_weighted_average() {
        let t = tally(&[(3_000, Score::Full), (1_000, Score::Half), (1_000, Score::Zero)]);
        assert_eq!(t.basis_points(), Some(7_000));
    }

    #[test]
    fn fr_40_a_bid_is_ready_at_exactly_the_least_score_and_not_just_under() {
        for (rule, full) in [(OVERALL_90, 9_000), (OTHERS_80, 8_000)] {
            assert_eq!(rule.band(&scored(&[], &some(full, 10_000 - full))), Some(Band::Go));
            assert_eq!(rule.band(&scored(&[], &some(full - 1, 10_001 - full))), Some(Band::Intermediate));
        }
    }

    #[test]
    fn fr_95_a_bid_without_rules_of_its_own_asks_for_80_percent_beside_the_gates() {
        assert_eq!(ReleaseRule::default(), OTHERS_80);
    }

    #[test]
    fn fr_40_the_no_go_line_sits_at_60_percent() {
        for rule in [OVERALL_90, OTHERS_80] {
            assert_eq!(rule.band(&scored(&[], &some(600, 400))), Some(Band::Intermediate));
            assert_eq!(rule.band(&scored(&[], &some(599, 401))), Some(Band::NoGo));
        }
    }

    #[test]
    fn fr_95_the_rule_for_the_others_leaves_the_gates_out_of_the_score() {
        // Five closed gates lift the overall score over 80%, and the others stand at 75%.
        let short = scored(&some(5, 0), &some(15, 5));
        assert_eq!(ReleaseRule::Overall(Threshold(8_000)).band(&short), Some(Band::Go));
        assert_eq!(OTHERS_80.band(&short), Some(Band::Intermediate));
        // Everything together stands at 64%. The others stand at 50%, which is NO-GO under this rule.
        assert_eq!(OTHERS_80.band(&scored(&some(5, 0), &some(6, 6))), Some(Band::NoGo));
        // The others reach 80%. The open gate shows in the gate count and not in the band.
        assert_eq!(OTHERS_80.band(&scored(&some(4, 1), &some(16, 4))), Some(Band::Go));
        assert_eq!(OTHERS_80.band(&scored(&some(3, 0), &[])), Some(Band::Go), "a section with gates alone");
    }

    #[test]
    fn a_score_of_nothing_has_no_band() {
        for rule in [OVERALL_90, OTHERS_80] {
            assert_eq!(rule.band(&Scored::default()), None);
        }
        assert_eq!(Tally::default().basis_points(), None);
    }

    #[test]
    fn fr_95_a_threshold_lies_between_70_and_100_percent() {
        for bp in [6_999, 10_001] {
            assert_eq!(Threshold::new(bp), Err(DomainError::ReleaseThresholdOutOfRange));
        }
        let wire = r#"{"kind":"others","at_least_bp":8000}"#;
        assert_eq!(serde_json::from_str::<ReleaseRule>(wire).unwrap(), OTHERS_80);
        assert_eq!(serde_json::to_string(&OTHERS_80).unwrap(), wire);
        assert!(serde_json::from_str::<ReleaseRule>(r#"{"kind":"overall","at_least_bp":500}"#).is_err());
    }

    #[test]
    fn merging_tallies_matches_counting_everything_at_once() {
        let a = tally(&[(2_000, Score::Full)]);
        let b = tally(&[(1_000, Score::Zero), (500, Score::Half)]);
        let all = tally(&[(2_000, Score::Full), (1_000, Score::Zero), (500, Score::Half)]);
        assert_eq!(a.merged(b), all);
    }
}
