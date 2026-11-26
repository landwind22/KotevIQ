//! Compliance Rail vocabulary: bands, thresholds and exact score arithmetic (FR-40, FR-41).
//!
//! Scores are summed in whole numbers, weight thousandths times half points, so a tender at
//! exactly 99% is GO on every PC. Floating point would decide that case by rounding error.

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

/// Where the bands start, in basis points. An organisation can tune them (FR-95).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawBands", into = "RawBands")]
pub struct BandThresholds {
    go_bp: u16,
    intermediate_bp: u16,
}

#[derive(Serialize, Deserialize)]
struct RawBands {
    go_bp: u16,
    intermediate_bp: u16,
}

impl BandThresholds {
    pub fn new(go_bp: u16, intermediate_bp: u16) -> Result<Self, DomainError> {
        if intermediate_bp < go_bp && go_bp <= 10_000 {
            Ok(Self { go_bp, intermediate_bp })
        } else {
            Err(DomainError::BandsOutOfOrder)
        }
    }

    pub const fn go_bp(self) -> u16 {
        self.go_bp
    }

    pub const fn intermediate_bp(self) -> u16 {
        self.intermediate_bp
    }
}

impl Default for BandThresholds {
    /// The plan's starting model: GO at 99% and above, NO-GO below 60%.
    fn default() -> Self {
        Self { go_bp: 9_900, intermediate_bp: 6_000 }
    }
}

impl TryFrom<RawBands> for BandThresholds {
    type Error = DomainError;
    fn try_from(raw: RawBands) -> Result<Self, Self::Error> {
        Self::new(raw.go_bp, raw.intermediate_bp)
    }
}

impl From<BandThresholds> for RawBands {
    fn from(bands: BandThresholds) -> Self {
        Self { go_bp: bands.go_bp, intermediate_bp: bands.intermediate_bp }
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

    /// The band for this score. `None` when nothing was counted: an empty section is not GO.
    pub fn band(self, bands: BandThresholds) -> Option<Band> {
        if self.is_empty() {
            return None;
        }
        let reaches = |bp: u16| u128::from(self.earned) * 10_000 >= u128::from(bp) * u128::from(self.possible);
        Some(if reaches(bands.go_bp) {
            Band::Go
        } else if reaches(bands.intermediate_bp) {
            Band::Intermediate
        } else {
            Band::NoGo
        })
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
    /// This line is an unmet pass/fail requirement, so it blocks the tender.
    pub blocks_gate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionReadiness {
    pub section_id: SectionId,
    pub tally: Tally,
    pub band: Option<Band>,
    /// How many pass/fail requirements in the section are still unmet.
    pub gate_open: u32,
    pub lines: Vec<ScoreLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenderReadiness {
    pub tally: Tally,
    pub band: Option<Band>,
    /// Any unmet pass/fail requirement blocks the tender whatever the percentage (FR-41).
    pub blocked: bool,
    pub sections: Vec<SectionReadiness>,
    pub computed_at: UtcMillis,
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

    #[test]
    fn fr_40_readiness_is_the_weighted_average() {
        let t = tally(&[(3_000, Score::Full), (1_000, Score::Half), (1_000, Score::Zero)]);
        assert_eq!(t.basis_points(), Some(7_000));
        assert_eq!(t.band(BandThresholds::default()), Some(Band::Intermediate));
    }

    #[test]
    fn fr_40_exactly_99_percent_is_go() {
        let mut scores = vec![(1_000, Score::Full); 99];
        scores.push((1_000, Score::Zero));
        let t = tally(&scores);
        assert_eq!(t.basis_points(), Some(9_900));
        assert_eq!(t.band(BandThresholds::default()), Some(Band::Go));
    }

    #[test]
    fn fr_40_just_under_99_percent_is_intermediate() {
        let mut scores = vec![(1_000, Score::Full); 197];
        scores.extend([(1_000, Score::Half), (1_000, Score::Zero), (1_000, Score::Zero)]);
        let t = tally(&scores);
        assert_eq!(t.basis_points(), Some(9_875));
        assert_eq!(t.band(BandThresholds::default()), Some(Band::Intermediate));
    }

    #[test]
    fn fr_40_the_no_go_line_sits_at_60_percent() {
        let bands = BandThresholds::default();
        assert_eq!(tally(&[(600, Score::Full), (400, Score::Zero)]).band(bands), Some(Band::Intermediate));
        assert_eq!(tally(&[(599, Score::Full), (401, Score::Zero)]).band(bands), Some(Band::NoGo));
    }

    #[test]
    fn an_empty_tally_has_no_band_and_no_score() {
        let empty = Tally::default();
        assert_eq!(empty.band(BandThresholds::default()), None);
        assert_eq!(empty.basis_points(), None);
    }

    #[test]
    fn fr_95_thresholds_are_configurable_but_must_stay_in_order() {
        let strict = BandThresholds::new(10_000, 8_000).unwrap();
        assert_eq!(tally(&[(1_000, Score::Full), (1_000, Score::Half)]).band(strict), Some(Band::NoGo));
        assert_eq!(BandThresholds::new(6_000, 6_000), Err(DomainError::BandsOutOfOrder));
        assert_eq!(BandThresholds::new(10_001, 6_000), Err(DomainError::BandsOutOfOrder));
        assert!(serde_json::from_str::<BandThresholds>(r#"{"go_bp":5000,"intermediate_bp":9000}"#).is_err());
    }

    #[test]
    fn merging_tallies_matches_counting_everything_at_once() {
        let a = tally(&[(2_000, Score::Full)]);
        let b = tally(&[(1_000, Score::Zero), (500, Score::Half)]);
        let all = tally(&[(2_000, Score::Full), (1_000, Score::Zero), (500, Score::Half)]);
        assert_eq!(a.merged(b), all);
    }
}
