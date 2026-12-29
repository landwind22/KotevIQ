//! Submission Quality Learning (FR-108): which weaknesses come back in our own submissions, department by department.
//! It never asks whether a bid was won. That is the winning history, in `winning.rs` (ADR-0077).

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::ReadinessCalculator as _;
use kotev_domain::ids::ReqId;
use kotev_domain::learning::{DepartmentQuality, SubmissionQuality, Weakness};
use kotev_domain::org::Department;
use kotev_domain::readiness::{ScoreReason, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::tender::DoubtOutcome;
use serde::{Deserialize, Serialize};

use crate::Rail;

/// Older submissions say little about how the team works today.
const LATEST: usize = 10;
/// Once is an accident.
const COMES_BACK: u32 = 2;
/// Two against two is the least that shows a direction.
const TREND_FROM: usize = 4;

const fn weakness(reason: ScoreReason) -> Option<Weakness> {
    match reason {
        ScoreReason::MetWithEvidence | ScoreReason::MetWithoutNeedOfEvidence => None,
        ScoreReason::MetByAuthorityReason => Some(Weakness::MetByReason),
        ScoreReason::MetButEvidenceExpired => Some(Weakness::ExpiredEvidence),
        ScoreReason::MetWithoutEvidence => Some(Weakness::NoEvidence),
        ScoreReason::PartlyMet | ScoreReason::PartlyMetButEvidenceExpired | ScoreReason::PartlyMetWithoutEvidence => {
            Some(Weakness::PartlyMet)
        }
        ScoreReason::NotMet => Some(Weakness::NotMet),
        ScoreReason::NotFound | ScoreReason::NotAnsweredYet => Some(Weakness::Unanswered),
    }
}

/// How each department's answers stand in `readiness`.
fn answers(state: &TenderState, readiness: &TenderReadiness) -> BTreeMap<Department, DepartmentQuality> {
    let mut departments: BTreeMap<Department, DepartmentQuality> = BTreeMap::new();
    for section in &readiness.sections {
        let Some(department) = state.sections.get(&section.section_id).map(|s| s.department) else { continue };
        let quality = departments.entry(department).or_default();
        for line in &section.lines {
            quality.requirements += 1;
            if let Some(weakness) = weakness(line.reason) {
                *quality.weak.entry(weakness).or_default() += 1;
            }
        }
    }
    departments.retain(|_, quality| quality.requirements > 0);
    departments
}

/// What `state` is weak in. `flags` knows every flag so far, because one can show only after the release that the AI was
/// wrong in it.
fn weaknesses(
    state: &TenderState,
    readiness: &TenderReadiness,
    flags: &TenderState,
) -> BTreeMap<Department, DepartmentQuality> {
    let mut departments = answers(state, readiness);
    let department_of = |req_id: &ReqId| {
        let requirement = state.requirements.get(req_id)?;
        state.sections.get(&requirement.section_id).map(|section| section.department)
    };
    let changed: BTreeSet<_> = state.approvals.iter().flat_map(|a| &a.insertions).map(|i| i.req_id).collect();
    let wrong: BTreeSet<_> = flags
        .doubts
        .values()
        .filter(|doubt| doubt.settled.as_ref().is_some_and(|settled| settled.outcome != DoubtOutcome::Stands))
        .map(|doubt| doubt.req_id)
        .collect();
    for (found, weakness) in [(changed, Weakness::ChangedAtTheEnd), (wrong, Weakness::AiWasWrong)] {
        for department in found.iter().filter_map(&department_of) {
            *departments.entry(department).or_default().weak.entry(weakness).or_default() += 1;
        }
    }
    departments
}

/// What the last release was weak in. `released` is the tender as that release left it, and `now` as it stands today.
pub fn submission_quality(released: &TenderState, now: &TenderState) -> Option<SubmissionQuality> {
    let tender_id = released.tender.as_ref()?.tender_id;
    let last = released.approvals.last()?;
    let departments = weaknesses(released, &Rail.compute(released, last.approved_at), now);
    Some(SubmissionQuality { tender_id, round: last.round, released_at: last.approved_at, departments })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    /// In a larger share of the newer submissions than of the older ones.
    MoreOften,
    LessOften,
    Same,
    /// Too few submissions to tell.
    Unknown,
}

/// A weakness that came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recurring {
    pub department: Department,
    pub weakness: Weakness,
    /// How many submissions had it, of those in which the department answered anything.
    pub submissions: u32,
    pub of: u32,
    pub trend: Trend,
    /// How many answers of the open bid have it now.
    pub in_this_bid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityLearning {
    /// The submissions looked at, which are the latest ones.
    pub submissions: u32,
    /// Those that the open bid has now come first, then the most frequent.
    pub recurring: Vec<Recurring>,
}

/// Whether the newer half of `had`, which starts with the newest, has the weakness more often than the older half.
fn trend(had: &[bool]) -> Trend {
    if had.len() < TREND_FROM {
        return Trend::Unknown;
    }
    let (newer, older) = had.split_at(had.len() / 2);
    let hits = |half: &[bool]| half.iter().filter(|had| **had).count();
    match (hits(newer) * older.len()).cmp(&(hits(older) * newer.len())) {
        std::cmp::Ordering::Greater => Trend::MoreOften,
        std::cmp::Ordering::Less => Trend::LessOften,
        std::cmp::Ordering::Equal => Trend::Same,
    }
}

/// What comes back in the latest submissions, held against the open bid. `past` may come in any order.
pub fn learn_quality(past: &[SubmissionQuality], state: &TenderState, readiness: &TenderReadiness) -> QualityLearning {
    let open = state.tender.as_ref().map(|tender| tender.tender_id);
    let mut past: Vec<_> = past.iter().filter(|quality| Some(quality.tender_id) != open).collect();
    past.sort_by_key(|quality| std::cmp::Reverse(quality.released_at));
    past.truncate(LATEST);
    let now = weaknesses(state, readiness, state);
    let mut had: BTreeMap<(Department, Weakness), Vec<bool>> = BTreeMap::new();
    for department in Department::ALL {
        let seen: Vec<_> = past.iter().filter_map(|quality| quality.departments.get(&department)).collect();
        for weakness in seen.iter().flat_map(|quality| quality.weak.keys()).collect::<BTreeSet<_>>() {
            let each = seen.iter().map(|quality| quality.weak.contains_key(weakness)).collect();
            had.insert((department, *weakness), each);
        }
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut recurring: Vec<_> = had
        .into_iter()
        .map(|((department, weakness), had)| Recurring {
            department,
            weakness,
            submissions: count(had.iter().filter(|had| **had).count()),
            of: count(had.len()),
            trend: trend(&had),
            in_this_bid: now.get(&department).and_then(|q| q.weak.get(&weakness)).copied().unwrap_or(0),
        })
        .filter(|found| found.submissions >= COMES_BACK)
        .collect();
    recurring.sort_by_key(|found| {
        let share = u64::from(found.submissions) * 10_000 / u64::from(found.of.max(1));
        (found.in_this_bid == 0, std::cmp::Reverse(share), found.department, found.weakness)
    });
    QualityLearning { submissions: count(past.len()), recurring }
}
