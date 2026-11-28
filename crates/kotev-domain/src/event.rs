//! Work Pack events. A Work Pack is a log of signed, encrypted events, one stream per tender.
//!
//! An event never changes meaning. A new field means a new schema version and an upcaster
//! that reads the old one. No event carries a path, a file name from a key holder's PC or
//! chunk text (rule C-19); `scripts` and the schema test in `kotev-app` enforce that.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::hlc::Hlc;
use crate::ids::{
    ApprovalId, DeadlineChangeId, DeviceId, DocId, EventId, KeyId, MilestoneId, MissingItemId, OrgId, ReqId, Salt,
    SectionId, VersionId, WorkpackId,
};
use crate::org::Department;
use crate::tender::{
    Channel, Confidence, DocKind, EvidenceRef, NonEmptyText, Outcome, OutputFile, PageNo, ReadabilityReport,
    RequirementKind, RequirementStatus, ReviewDecision, Sha256Hex, Supersession, Weight,
};
use crate::time::{Deadline, PlainDate, UtcMillis};

/// The fields of the sync envelope that travel in the clear, outside the ciphertext.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EventMeta {
    /// The hash of the other three fields and of the payload's exact bytes. Nobody chooses it.
    pub event_id: EventId,
    pub workpack_id: WorkpackId,
    pub key_epoch: u32,
    pub device_id: DeviceId,
}

/// The payload schema version this build writes and reads. A build refuses a payload with any
/// other version, so an old app never misreads an event from a newer one.
pub const PAYLOAD_SCHEMA_VERSION: u16 = 1;

/// What the ciphertext decrypts to. Its exact bytes are part of the event's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventPayload {
    /// Schema version of the body.
    pub v: u16,
    pub salt: Salt,
    /// The author device's count of its own events in this Work Pack, starting at 1. A PC's
    /// events apply only in this order, and a removal names the last number accepted.
    pub seq: u64,
    pub hlc: Hlc,
    pub author_key_id: KeyId,
    /// The author's own clock when the event was written.
    pub created_at: UtcMillis,
    /// The newest events the author had seen. An event is applied only after these.
    pub prev_event_ids: Vec<EventId>,
    #[serde(flatten)]
    pub body: EventBody,
}

/// One event as a PC stores it after verifying the signature and decrypting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedEvent {
    pub meta: EventMeta,
    pub payload: EventPayload,
}

/// An event its author has written and not yet named. The domain cannot hash, so only the
/// `EventNames` port turns a draft into a [`RecordedEvent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub workpack_id: WorkpackId,
    pub key_epoch: u32,
    pub device_id: DeviceId,
    pub payload: EventPayload,
}

impl Draft {
    /// The event under `event_id`, the name `EventNames` gives this draft.
    pub fn named(self, event_id: EventId) -> RecordedEvent {
        let Self { workpack_id, key_epoch, device_id, payload } = self;
        RecordedEvent { meta: EventMeta { event_id, workpack_id, key_epoch, device_id }, payload }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "body")]
pub enum EventBody {
    // Tender set-up
    TenderCreated(TenderCreated),
    DocumentAdded(DocumentAdded),
    RequirementsExtracted(RequirementsExtracted),
    RequirementReassigned(RequirementReassigned),
    DeadlineConfirmed(DeadlineConfirmed),
    DeadlineChanged(DeadlineChanged),
    MilestoneSet(MilestoneSet),
    CriticalFlagSet(CriticalFlagSet),
    // Section work
    SectionVersionPublished(SectionVersionPublished),
    ManifestPublished(ManifestPublished),
    RequirementOverridden(RequirementOverridden),
    MissingItemOpened(MissingItemOpened),
    MissingItemRequested(MissingItemRequested),
    MissingItemResolved(MissingItemResolved),
    MissingItemWaived(MissingItemWaived),
    // Authority rounds
    ImportedForPolish(ImportedForPolish),
    ApprovalReleased(ApprovalReleased),
    ReviewDecided(ReviewDecided),
    // Close-out and keys
    TenderSubmitted(TenderSubmitted),
    OutcomeRecorded(OutcomeRecorded),
    KeyEpochRotated(KeyEpochRotated),
    TenderShredRequested(TenderShredRequested),
}

impl EventBody {
    /// The schema version this build writes for the body.
    pub const fn schema_version(&self) -> u16 {
        PAYLOAD_SCHEMA_VERSION
    }

    /// The event type as it appears in the payload and the audit log.
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::TenderCreated(_) => "TenderCreated",
            Self::DocumentAdded(_) => "DocumentAdded",
            Self::RequirementsExtracted(_) => "RequirementsExtracted",
            Self::RequirementReassigned(_) => "RequirementReassigned",
            Self::DeadlineConfirmed(_) => "DeadlineConfirmed",
            Self::DeadlineChanged(_) => "DeadlineChanged",
            Self::MilestoneSet(_) => "MilestoneSet",
            Self::CriticalFlagSet(_) => "CriticalFlagSet",
            Self::SectionVersionPublished(_) => "SectionVersionPublished",
            Self::ManifestPublished(_) => "ManifestPublished",
            Self::RequirementOverridden(_) => "RequirementOverridden",
            Self::MissingItemOpened(_) => "MissingItemOpened",
            Self::MissingItemRequested(_) => "MissingItemRequested",
            Self::MissingItemResolved(_) => "MissingItemResolved",
            Self::MissingItemWaived(_) => "MissingItemWaived",
            Self::ImportedForPolish(_) => "ImportedForPolish",
            Self::ApprovalReleased(_) => "ApprovalReleased",
            Self::ReviewDecided(_) => "ReviewDecided",
            Self::TenderSubmitted(_) => "TenderSubmitted",
            Self::OutcomeRecorded(_) => "OutcomeRecorded",
            Self::KeyEpochRotated(_) => "KeyEpochRotated",
            Self::TenderShredRequested(_) => "TenderShredRequested",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionSeed {
    pub section_id: SectionId,
    pub department: Department,
    pub owner_key_id: KeyId,
}

/// Opens a Work Pack. Its Work Pack ID, which is also the tender's ID, is the name of this
/// event under the all-zero Work Pack field, so it covers the creating device and the whole
/// body. An envelope with this body opens only in that Work Pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenderCreated {
    pub org_id: OrgId,
    pub title: NonEmptyText,
    pub buyer: Option<String>,
    pub reference_no: Option<String>,
    pub jurisdiction: Option<String>,
    pub sections: Vec<SectionSeed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentAdded {
    pub doc_id: DocId,
    pub file_name: NonEmptyText,
    pub sha256: Sha256Hex,
    pub pages: Option<u32>,
    #[serde(flatten)]
    pub kind: DocKind,
    pub readability: ReadabilityReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRequirement {
    pub req_id: ReqId,
    pub section_id: SectionId,
    pub shared_with: BTreeSet<SectionId>,
    pub clause_ref: Option<String>,
    pub page: PageNo,
    pub quote: NonEmptyText,
    pub kind: RequirementKind,
    pub mandatory: bool,
    pub pass_fail: bool,
    pub condition: Option<String>,
    pub weight: Weight,
    pub confidence: Option<Confidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Superseded {
    pub req_id: ReqId,
    pub by: Supersession,
}

/// The sectionaliser ran over one document. An addendum run also retires the rows it replaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementsExtracted {
    pub doc_id: DocId,
    pub requirements: Vec<NewRequirement>,
    pub superseded: Vec<Superseded>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementReassigned {
    pub req_id: ReqId,
    pub to_section_id: SectionId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadlineConfirmed {
    pub deadline: Deadline,
    pub submission_method: NonEmptyText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadlineChanged {
    pub change_id: DeadlineChangeId,
    pub deadline: Deadline,
    /// The addendum that moved the deadline, when one did.
    pub source_doc_id: Option<DocId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneSet {
    pub milestone_id: MilestoneId,
    pub name: NonEmptyText,
    pub due_at: UtcMillis,
    pub channels: BTreeSet<Channel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriticalFlagSet {
    pub critical: bool,
}

/// A new immutable version of a section. The encrypted draft travels as a separate object
/// named by `version_id`, the SHA-256 of its stored bytes, so any holder can check it before
/// decrypting and a host can check it with no key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionVersionPublished {
    pub version_id: VersionId,
    pub section_id: SectionId,
    pub seq: u32,
    pub parent_version_id: Option<VersionId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub req_id: ReqId,
    pub status: RequirementStatus,
    pub evidence: Vec<EvidenceRef>,
}

/// The small manifest that drives readiness: which requirements a version covers and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestPublished {
    pub version_id: VersionId,
    pub entries: Vec<ManifestEntry>,
}

/// The Authority sets a status that evidence alone does not support, with a logged reason (C-04).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementOverridden {
    pub req_id: ReqId,
    pub status: RequirementStatus,
    pub reason: NonEmptyText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingItemOpened {
    pub item_id: MissingItemId,
    pub req_id: ReqId,
    pub brief: NonEmptyText,
    pub required_format: Option<String>,
    pub standard_ref: Option<String>,
    pub source_hint: Option<String>,
    pub owner_key_id: KeyId,
    pub due_date: Option<PlainDate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingItemRequested {
    pub item_id: MissingItemId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingItemResolved {
    pub item_id: MissingItemId,
    pub evidence: EvidenceRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingItemWaived {
    pub item_id: MissingItemId,
    pub reason: NonEmptyText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedForPolish {
    pub round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalReleased {
    pub approval_id: ApprovalId,
    pub round: u32,
    pub change_count: u32,
    pub acknowledged_gaps: BTreeSet<ReqId>,
    pub outputs: Vec<OutputFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDecided {
    pub approval_id: ApprovalId,
    pub section_id: SectionId,
    pub decision: ReviewDecision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenderSubmitted {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeRecorded {
    pub outcome: Outcome,
    /// Days to keep the Work Pack after close, from the organisation's policy (C-15).
    pub retention_days: u32,
}

/// The last event the Authority accepts from a PC it removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutOff {
    pub device_id: DeviceId,
    /// The highest sequence number the Authority's PC had settled from that PC when it
    /// rotated. Zero when it held none.
    pub last_seq: u64,
}

/// The Authority moves the tender to a new content key. The key itself travels in key grants
/// beside the event stream, never inside an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEpochRotated {
    pub new_epoch: u32,
    /// PCs that leave the tender here. Whatever each wrote up to its `last_seq` stays applied.
    /// Every event it numbers higher is refused, whatever clock value that event carries.
    pub cut_offs: Vec<CutOff>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShredReason {
    RetentionReached,
    /// The client deleted the Work Pack early with the organisation's key (FR-88).
    ClientRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenderShredRequested {
    pub reason: ShredReason,
}
