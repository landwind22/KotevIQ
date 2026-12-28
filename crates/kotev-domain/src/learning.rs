//! What stays on record of a finished bid, for the two ways the app learns (ADR-0077). Submission quality looks at our
//! own work, whoever won. The winning history looks at who won. Neither record holds words of a tender or of a draft,
//! so both may outlive the tender (C-15).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::WorkpackId;
use crate::org::Department;
use crate::time::UtcMillis;

/// What can be weak in the answer to a requirement on the day of the release (FR-108).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weakness {
    Unanswered,
    NotMet,
    PartlyMet,
    NoEvidence,
    ExpiredEvidence,
    /// It counted as met only because the Authority gave a reason.
    MetByReason,
    /// The Authority put a text in after the lead was done.
    ChangedAtTheEnd,
    /// The AI had read or written it wrong, and the Authority settled a flag on it.
    AiWasWrong,
}

/// How one department did in one release.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DepartmentQuality {
    pub requirements: u32,
    /// How many of its requirements had each weakness.
    pub weak: BTreeMap<Weakness, u32>,
}

/// What the last release of one tender was weak in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionQuality {
    pub tender_id: WorkpackId,
    pub round: u32,
    pub released_at: UtcMillis,
    pub departments: BTreeMap<Department, DepartmentQuality>,
}

/// Why a buyer gave a tender to someone else, or why there was no bid (FR-109). A fixed list, because reasons in free
/// words cannot be counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LossReason {
    Price,
    TechnicalScore,
    NotConforming,
    TrackRecord,
    LocalContent,
    DeliveryTime,
    Capacity,
    BuyerStopped,
    Other,
}
