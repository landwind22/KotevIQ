//! Compliance Rail vocabulary: bands, the release rule and exact score arithmetic (FR-40, FR-41).
//!
//! Scores are summed in whole numbers, weight thousandths times quarter points, so a tender at
//! exactly its least score is GO on every PC. Floating point would decide that case by rounding error.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::ids::{ReqId, SectionId};
use crate::tender::{Importance, Score, Weight};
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

/// From here a bid is a good one, in basis points. It may still not go out before it reaches the least score of its rule.
pub const GOOD_BP: u16 = 8_000;

/// So near to the least score, a small change of one weight can turn the answer over (ADR-0082).
const CLOSE_CALL_BP: u16 = 200;

/// Which formula made a score. A saved score names it, so that nobody compares two that were counted differently.
/// Model 1 counted "partly met" as half with or without a document, and "met" without one as nothing.
pub const READINESS_MODEL: u16 = 2;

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
    /// The owner's choice: the gates at 100%, and everything else at 90% or more (ADR-0083).
    fn default() -> Self {
        Self::Others(Threshold(9_000))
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

    /// The same choice between two saved scores.
    pub fn deciding_of(self, all_bp: u16, others_bp: Option<u16>) -> u16 {
        match self {
            Self::Others(_) => others_bp.unwrap_or(all_bp),
            Self::Overall(_) => all_bp,
        }
    }

    /// Whether the score is a good one that the rule does not accept yet.
    pub fn is_nearly_reached(self, score: &Scored) -> bool {
        self.band(score) == Some(Band::Intermediate) && self.deciding(score).reaches(GOOD_BP)
    }

    /// Whether the score stands so near to the least one that the weights decide the answer.
    pub fn is_close_call(self, score: &Scored) -> bool {
        self.deciding(score).basis_points().is_some_and(|bp| bp.abs_diff(self.threshold().get()) <= CLOSE_CALL_BP)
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
        self.earned = self.earned.saturating_add(weight * score.quarter_points());
        self.possible = self.possible.saturating_add(weight * Score::Full.quarter_points());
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
    /// The tender asks for no document.
    MetWithoutNeedOfEvidence,
    /// Claimed met, but every attached document has expired.
    MetButEvidenceExpired,
    /// Claimed met with nothing attached.
    MetWithoutEvidence,
    /// With a document, or with no need of one.
    PartlyMet,
    PartlyMetButEvidenceExpired,
    PartlyMetWithoutEvidence,
    NotMet,
    NotFound,
    NotAnsweredYet,
}

impl ScoreReason {
    pub const fn is_expired(self) -> bool {
        matches!(self, Self::MetButEvidenceExpired | Self::PartlyMetButEvidenceExpired)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreLine {
    pub req_id: ReqId,
    pub weight: Weight,
    pub score: Score,
    pub reason: ScoreReason,
    /// A mandatory gate stands beside the score of everything else.
    pub is_gate: bool,
    pub needs_document: bool,
    /// This line is an open mandatory gate, so it blocks the tender.
    pub blocks_gate: bool,
}

impl ScoreLine {
    /// A critical requirement that nobody has begun to meet holds the release, as an open gate does (ADR-0082).
    pub fn is_open_critical(&self) -> bool {
        !self.is_gate && self.score == Score::Zero && Importance::from(self.weight) == Importance::Critical
    }
}

/// One clause that the evaluators of a blind test score (FR-100).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Criterion {
    pub req_id: ReqId,
    pub weight: Weight,
    /// The Compliance Rail gave the clause every point.
    pub counted_in_full: bool,
}

/// How many requirements stand where. The client asked for these beside every saved score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ItemCounts {
    pub answered: u32,
    pub partly_answered: u32,
    pub unanswered: u32,
    /// Of those that need a document.
    pub with_document: u32,
    pub document_missing: u32,
    /// Somebody who runs the bid said, with a reason, that these are no part of it.
    pub not_applicable: u32,
}

impl ItemCounts {
    #[must_use]
    pub const fn merged(self, other: Self) -> Self {
        Self {
            answered: self.answered + other.answered,
            partly_answered: self.partly_answered + other.partly_answered,
            unanswered: self.unanswered + other.unanswered,
            with_document: self.with_document + other.with_document,
            document_missing: self.document_missing + other.document_missing,
            not_applicable: self.not_applicable + other.not_applicable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionReadiness {
    pub section_id: SectionId,
    pub score: Scored,
    pub band: Option<Band>,
    /// How many mandatory gates in the section are still open.
    pub gate_open: u32,
    pub counts: ItemCounts,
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
    /// Critical requirements at zero. Mandatory gates are counted beside them.
    pub open_critical: u32,
    /// The score reaches [`GOOD_BP`] and not yet the least one.
    pub nearly_reached: bool,
    /// The score is within two points of the least one.
    pub close_call: bool,
    pub sections: Vec<SectionReadiness>,
    pub computed_at: UtcMillis,
}

impl TenderReadiness {
    /// Whether the bid may be released: every gate is closed, every doubt is settled, no critical requirement stands at
    /// zero and the score reaches the rule of the tender.
    pub fn is_ready(&self) -> bool {
        self.nothing_but_the_score_holds() && self.band == Some(Band::Go)
    }

    /// A good bid that may not go out yet: it lacks nothing but the last points of its score.
    pub fn is_good(&self) -> bool {
        self.nothing_but_the_score_holds() && self.nearly_reached
    }

    fn nothing_but_the_score_holds(&self) -> bool {
        !self.blocked && self.open_doubts == 0 && self.open_critical == 0
    }

    pub fn counts(&self) -> ItemCounts {
        self.sections.iter().fold(ItemCounts::default(), |total, section| total.merged(section.counts))
    }

    fn lines(&self) -> impl Iterator<Item = &ScoreLine> {
        self.sections.iter().flat_map(|section| &section.lines)
    }
}

/// Why the score that the rule asks for moved, in basis points. The three parts add up to the whole move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ScoreChange {
    /// Other requirements count, or the same ones count in another way: an addendum, a ruling, a new rule.
    pub scope_bp: i32,
    /// Documents ran out.
    pub expired_bp: i32,
    /// Answers and documents of the team.
    pub work_bp: i32,
}

impl ScoreChange {
    pub const fn total(self) -> i32 {
        self.scope_bp + self.expired_bp + self.work_bp
    }
}

/// Splits the move between two readings of one tender, each with the release rule of its time. `None` while either has no
/// score. The parts are taken in a fixed order, scope first, so every PC splits a move in the same way.
pub fn explain_change(
    (before, rule_then): (&TenderReadiness, ReleaseRule),
    (after, rule_now): (&TenderReadiness, ReleaseRule),
) -> Option<ScoreChange> {
    let start = i32::from(rule_then.deciding(&before.score).basis_points()?);
    let end = i32::from(rule_now.deciding(&after.score).basis_points()?);
    let then: BTreeMap<ReqId, &ScoreLine> = before.lines().map(|line| (line.req_id, line)).collect();
    // The requirements of now, and for each either its score of then or that of now.
    let mixed = |takes_new: &dyn Fn(&ScoreLine, &ScoreLine) -> bool| {
        let mut scored = Scored::default();
        for line in after.lines() {
            let old = then.get(&line.req_id).filter(|old| !takes_new(old, line));
            scored.add(line.weight, old.map_or(line.score, |old| old.score), line.is_gate);
        }
        rule_now.deciding(&scored).basis_points().map(i32::from)
    };
    let recounted = |old: &ScoreLine, new: &ScoreLine| old.needs_document != new.needs_document;
    let ran_out = |old: &ScoreLine, new: &ScoreLine| new.reason.is_expired() && new.score < old.score;
    let after_scope = mixed(&recounted)?;
    let after_expiry = mixed(&|old, new| recounted(old, new) || ran_out(old, new))?;
    Some(ScoreChange {
        scope_bp: after_scope - start,
        expired_bp: after_expiry - after_scope,
        work_bp: end - after_expiry,
    })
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
    fn fr_95_a_bid_without_rules_of_its_own_asks_for_90_percent_beside_the_gates() {
        assert_eq!(ReleaseRule::default(), ReleaseRule::Others(Threshold(9_000)));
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

    fn line(id: u8, weight: u32, score: Score, reason: ScoreReason, is_gate: bool, needs_document: bool) -> ScoreLine {
        use crate::ids::Uuid7;
        ScoreLine {
            req_id: Uuid7::from_parts(u64::from(id), &[id; 10]).into(),
            weight: Weight::from_thousandths(weight).unwrap(),
            score,
            reason,
            is_gate,
            needs_document,
            blocks_gate: false,
        }
    }

    fn section_of(id: u8, counts: ItemCounts, lines: Vec<ScoreLine>) -> SectionReadiness {
        use crate::ids::Uuid7;
        let mut score = Scored::default();
        for l in &lines {
            score.add(l.weight, l.score, l.is_gate);
        }
        SectionReadiness {
            section_id: Uuid7::from_parts(100 + u64::from(id), &[id; 10]).into(),
            score,
            band: ReleaseRule::default().band(&score),
            gate_open: 0,
            counts,
            lines,
        }
    }

    fn readiness_of(sections: Vec<SectionReadiness>, rule: ReleaseRule) -> TenderReadiness {
        let score = sections.iter().fold(Scored::default(), |total, s| total.merged(s.score));
        TenderReadiness {
            score,
            band: rule.band(&score),
            blocked: false,
            open_doubts: 0,
            open_critical: 0,
            nearly_reached: rule.is_nearly_reached(&score),
            close_call: rule.is_close_call(&score),
            sections,
            computed_at: UtcMillis::new(0).unwrap(),
        }
    }

    #[test]
    fn fr_95_release_rule_deciding_nearly_reached_and_close_call() {
        let gates_only = scored(&some(3, 0), &[]);
        assert_eq!(ReleaseRule::Others(Threshold(9_000)).deciding(&gates_only), gates_only.all);
        let mixed = scored(&some(1, 0), &some(8, 2));
        assert_eq!(ReleaseRule::Others(Threshold(9_000)).deciding(&mixed), mixed.others);
        assert_eq!(ReleaseRule::Overall(Threshold(9_000)).deciding(&mixed), mixed.all);

        assert_eq!(ReleaseRule::Others(Threshold(9_000)).deciding_of(8_500, Some(7_500)), 7_500);
        assert_eq!(ReleaseRule::Others(Threshold(9_000)).deciding_of(8_500, None), 8_500);
        assert_eq!(ReleaseRule::Overall(Threshold(9_000)).deciding_of(8_500, Some(7_500)), 8_500);

        let rule = OTHERS_80;
        let go = scored(&[], &some(8, 2));
        let rule_90 = ReleaseRule::Others(Threshold(9_000));
        assert!(rule_90.is_nearly_reached(&go));
        assert!(!rule_90.is_nearly_reached(&scored(&[], &some(7_999, 2_001))));
        assert!(!rule_90.is_nearly_reached(&scored(&[], &some(9, 1))));
        assert!(!rule_90.is_nearly_reached(&scored(&[], &some(5, 5))));
        assert!(!rule.is_nearly_reached(&Scored::default()));

        assert!(rule_90.is_close_call(&scored(&[], &some(8_800, 1_200))));
        assert!(rule_90.is_close_call(&scored(&[], &some(9_000, 1_000))));
        assert!(rule_90.is_close_call(&scored(&[], &some(9_200, 800))));
        assert!(!rule_90.is_close_call(&scored(&[], &some(8_799, 1_201))));
        assert!(!rule_90.is_close_call(&scored(&[], &some(9_201, 799))));
        assert!(!rule_90.is_close_call(&Scored::default()));
    }

    #[test]
    fn fr_42_score_reason_score_line_counts_and_readiness_guards() {
        for (reason, expected) in [
            (ScoreReason::MetWithEvidence, false),
            (ScoreReason::MetByAuthorityReason, false),
            (ScoreReason::MetWithoutNeedOfEvidence, false),
            (ScoreReason::MetButEvidenceExpired, true),
            (ScoreReason::MetWithoutEvidence, false),
            (ScoreReason::PartlyMet, false),
            (ScoreReason::PartlyMetButEvidenceExpired, true),
            (ScoreReason::PartlyMetWithoutEvidence, false),
            (ScoreReason::NotMet, false),
            (ScoreReason::NotFound, false),
            (ScoreReason::NotAnsweredYet, false),
        ] {
            assert_eq!(reason.is_expired(), expected, "{reason:?}");
        }

        assert!(line(1, 3_000, Score::Zero, ScoreReason::NotMet, false, true).is_open_critical());
        assert!(!line(1, 3_000, Score::Zero, ScoreReason::NotMet, true, true).is_open_critical());
        assert!(!line(1, 3_000, Score::Quarter, ScoreReason::PartlyMet, false, true).is_open_critical());
        assert!(!line(1, 2_000, Score::Zero, ScoreReason::NotMet, false, true).is_open_critical());

        let c1 = ItemCounts {
            answered: 2,
            partly_answered: 3,
            unanswered: 5,
            with_document: 7,
            document_missing: 11,
            not_applicable: 13,
        };
        let c2 = ItemCounts {
            answered: 3,
            partly_answered: 5,
            unanswered: 7,
            with_document: 11,
            document_missing: 13,
            not_applicable: 17,
        };
        let ready = readiness_of(vec![section_of(1, c1, vec![]), section_of(2, c2, vec![])], ReleaseRule::default());
        assert_eq!(
            ready.counts(),
            ItemCounts {
                answered: 5,
                partly_answered: 8,
                unanswered: 12,
                with_document: 18,
                document_missing: 24,
                not_applicable: 30,
            }
        );

        let a = Scored {
            all: tally(&[(1_000, Score::Full), (1_000, Score::Zero)]),
            others: tally(&[(1_000, Score::Full)]),
        };
        let b = Scored { all: tally(&[(1_000, Score::Half)]), others: tally(&[(1_000, Score::Half)]) };
        assert_eq!(a.merged(b).all.basis_points(), Some(5_000));
        assert_eq!(a.merged(b).others.basis_points(), Some(7_500));

        let base_ready = TenderReadiness { band: Some(Band::Go), nearly_reached: false, ..ready.clone() };
        let base_good = TenderReadiness { band: Some(Band::Intermediate), nearly_reached: true, ..ready };
        assert!(base_ready.is_ready() && !base_ready.is_good());
        assert!(!base_good.is_ready() && base_good.is_good());
        for blocked in [
            TenderReadiness { blocked: true, ..base_ready.clone() },
            TenderReadiness { open_doubts: 1, ..base_ready.clone() },
            TenderReadiness { open_critical: 1, ..base_ready.clone() },
        ] {
            assert!(!blocked.is_ready());
        }
        for blocked in [
            TenderReadiness { blocked: true, ..base_good.clone() },
            TenderReadiness { open_doubts: 1, ..base_good.clone() },
            TenderReadiness { open_critical: 1, ..base_good.clone() },
        ] {
            assert!(!blocked.is_good());
        }
        let plain_mid = TenderReadiness { band: Some(Band::Intermediate), nearly_reached: false, ..base_ready };
        assert!(!plain_mid.is_ready() && !plain_mid.is_good());

        assert_eq!(ScoreChange { scope_bp: 2, expired_bp: 3, work_bp: 5 }.total(), 10);
        assert_eq!(ScoreChange { scope_bp: 200, expired_bp: -50, work_bp: 300 }.total(), 450);
    }

    #[test]
    fn fr_42_explain_change_splits_scope_expiry_and_work_and_handles_edge_cases() {
        let rule = ReleaseRule::default();
        let empty = readiness_of(vec![], rule);
        let non_empty = readiness_of(
            vec![section_of(
                1,
                ItemCounts::default(),
                vec![line(1, 1_000, Score::Full, ScoreReason::MetWithEvidence, false, true)],
            )],
            rule,
        );
        assert_eq!(explain_change((&empty, rule), (&non_empty, rule)), None);
        assert_eq!(explain_change((&non_empty, rule), (&empty, rule)), None);

        let before = readiness_of(
            vec![section_of(
                1,
                ItemCounts::default(),
                vec![
                    line(1, 1_000, Score::Half, ScoreReason::MetWithoutEvidence, false, true),
                    line(2, 1_000, Score::Full, ScoreReason::MetWithEvidence, false, true),
                    line(3, 1_000, Score::Zero, ScoreReason::NotAnsweredYet, false, true),
                    line(4, 1_000, Score::Half, ScoreReason::MetButEvidenceExpired, false, true),
                    line(5, 1_000, Score::Full, ScoreReason::MetWithEvidence, false, true),
                    line(6, 1_000, Score::Quarter, ScoreReason::PartlyMetButEvidenceExpired, false, true),
                ],
            )],
            rule,
        );
        let after = readiness_of(
            vec![section_of(
                1,
                ItemCounts::default(),
                vec![
                    line(1, 1_000, Score::Full, ScoreReason::MetWithoutNeedOfEvidence, false, false),
                    line(2, 1_000, Score::Half, ScoreReason::MetButEvidenceExpired, false, true),
                    line(3, 1_000, Score::Full, ScoreReason::MetWithEvidence, false, true),
                    line(4, 1_000, Score::Half, ScoreReason::MetButEvidenceExpired, false, true),
                    line(5, 1_000, Score::Zero, ScoreReason::NotMet, false, true),
                    line(6, 1_000, Score::Half, ScoreReason::MetButEvidenceExpired, false, true),
                ],
            )],
            rule,
        );
        let change = explain_change((&before, rule), (&after, rule)).unwrap();
        assert_eq!(change, ScoreChange { scope_bp: 834, expired_bp: -834, work_bp: 417 });
        let expected_total = i32::from(after.score.others.basis_points().unwrap())
            - i32::from(before.score.others.basis_points().unwrap());
        assert_eq!(change.total(), expected_total);

        let only_scope_before = readiness_of(
            vec![section_of(
                1,
                ItemCounts::default(),
                vec![line(1, 1_000, Score::Half, ScoreReason::MetWithoutEvidence, false, true)],
            )],
            rule,
        );
        let only_scope_after = readiness_of(
            vec![section_of(
                1,
                ItemCounts::default(),
                vec![line(1, 1_000, Score::Full, ScoreReason::MetWithoutNeedOfEvidence, false, false)],
            )],
            rule,
        );
        assert_eq!(
            explain_change((&only_scope_before, rule), (&only_scope_after, rule)),
            Some(ScoreChange { scope_bp: 5_000, expired_bp: 0, work_bp: 0 })
        );

        let only_exp_before = readiness_of(
            vec![section_of(
                1,
                ItemCounts::default(),
                vec![line(1, 1_000, Score::Full, ScoreReason::MetWithEvidence, false, true)],
            )],
            rule,
        );
        let only_exp_after = readiness_of(
            vec![section_of(
                1,
                ItemCounts::default(),
                vec![line(1, 1_000, Score::Half, ScoreReason::MetButEvidenceExpired, false, true)],
            )],
            rule,
        );
        assert_eq!(
            explain_change((&only_exp_before, rule), (&only_exp_after, rule)),
            Some(ScoreChange { scope_bp: 0, expired_bp: -5_000, work_bp: 0 })
        );
    }
}
