//! Work Pack events. A Work Pack is a log of signed, encrypted events, one stream per tender.
//!
//! An event never changes meaning. A new field means a new schema version and an upcaster
//! that reads the old one. No event carries a path, a file name from a key holder's PC or
//! chunk text (rule C-19); `scripts` and the schema test in `kotev-app` enforce that.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::gates::MandatoryComponents;
use crate::ids::{
    ApprovalId, Attestation, DeadlineChangeId, DeviceId, DocId, DoubtId, EventId, KeyCommitment, KeyId, MilestoneId,
    MissingItemId, OrgId, ReqId, Salt, SectionId, VersionId, WorkpackId,
};
use crate::learning::LossReason;
use crate::org::{Actor, Department, Role};
use crate::readiness::ReleaseRule;
use crate::suggestion::Insertion;
use crate::tender::{
    AiOutput, Channel, Confidence, Counting, DocKind, DoubtKind, DoubtOutcome, EvidenceRef, NonEmptyText, Outcome,
    OutputFile, PageNo, ReadabilityReport, RequirementKind, RequirementStatus, ReviewDecision, Sha256Hex, Supersession,
    Weight,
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

/// The rules version this build writes and reads. A build refuses an event under any other
/// version, so an old app never folds an event by rules it does not know.
pub const RULES_VERSION: u16 = 1;

/// The most events a statement names in `after`, so folding stays near linear in the events.
pub const MAX_AFTER: usize = 64;

/// What the ciphertext decrypts to: one statement. Its exact bytes are part of the event's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventPayload {
    pub rules: u16,
    pub salt: Salt,
    /// With the envelope's device and `office`, the author as the signed directory lists it.
    pub author_key_id: KeyId,
    pub office: Role,
    /// The author device's previous event in this Work Pack. It is also in `after`.
    pub own_prev: Option<EventId>,
    /// The heads the author held when it wrote. The event waits until all of them are held.
    pub after: BTreeSet<EventId>,
    /// The author's own clock when it wrote.
    pub written_at: UtcMillis,
    /// Written by the sequencer: the batch this event closes, without itself, in apply order.
    pub order: Vec<EventId>,
    /// The key of the epoch this event starts, committed to: in the creation and in a rotation.
    /// Absent in every other event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_commitment: Option<KeyCommitment>,
    #[serde(flatten)]
    pub body: EventBody,
}

impl EventPayload {
    /// At most [`MAX_AFTER`] links, and the previous own event among them. `open` refuses any other.
    pub fn links_are_valid(&self) -> bool {
        self.after.len() <= MAX_AFTER && self.own_prev.is_none_or(|own| self.after.contains(&own))
    }
}

/// One event as a PC stores it after verifying the signature and decrypting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedEvent {
    pub meta: EventMeta,
    pub payload: EventPayload,
    /// The recovery key's signature over the event's name, kept only once it verified. Not part
    /// of the name, so it travels beside the payload in the author's envelope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attestation: Option<Attestation>,
}

impl RecordedEvent {
    /// Whether the organisation's recovery key attested the event.
    pub const fn attested(&self) -> bool {
        self.attestation.is_some()
    }

    /// Whether this is one of the two events on which the kit's word counts, written by the PC that may write them.
    pub fn is_the_kits_to_attest(&self) -> bool {
        let body = &self.payload.body;
        self.payload.office == Role::Authority
            && matches!(body, EventBody::TakeOver(_) | EventBody::TenderShredRequested(_))
    }

    pub fn author(&self) -> Actor {
        Actor { key_id: self.payload.author_key_id, device_id: self.meta.device_id, role: self.payload.office }
    }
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
        RecordedEvent { meta: EventMeta { event_id, workpack_id, key_epoch, device_id }, payload, attestation: None }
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
    SectionReassigned(SectionReassigned),
    BidRulesSet(BidRulesSet),
    GateRuled(GateRuled),
    CountingRuled(CountingRuled),
    DoubtRaised(DoubtRaised),
    DoubtSettled(DoubtSettled),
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
    HandOver(HandOver),
    TakeOver(TakeOver),
    TenderShredRequested(TenderShredRequested),
    ShredConfirmed(ShredConfirmed),
}

impl EventBody {
    /// The event type as it appears in the payload and the audit log.
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::TenderCreated(_) => "TenderCreated",
            Self::DocumentAdded(_) => "DocumentAdded",
            Self::RequirementsExtracted(_) => "RequirementsExtracted",
            Self::RequirementReassigned(_) => "RequirementReassigned",
            Self::SectionReassigned(_) => "SectionReassigned",
            Self::BidRulesSet(_) => "BidRulesSet",
            Self::GateRuled(_) => "GateRuled",
            Self::CountingRuled(_) => "CountingRuled",
            Self::DoubtRaised(_) => "DoubtRaised",
            Self::DoubtSettled(_) => "DoubtSettled",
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
            Self::HandOver(_) => "HandOver",
            Self::TakeOver(_) => "TakeOver",
            Self::TenderShredRequested(_) => "TenderShredRequested",
            Self::ShredConfirmed(_) => "ShredConfirmed",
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
    /// The Authority-office device whose own events close batches, until a hand-over or a take-over.
    pub sequencer: DeviceId,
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

/// A section goes to another key holder, with everything done in it so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionReassigned {
    pub section_id: SectionId,
    pub to_key_id: KeyId,
}

/// When this bid may be released, and what it cannot do without.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidRulesSet {
    pub release: ReleaseRule,
    pub components: MandatoryComponents,
}

/// Someone read one clause and said whether it is a mandatory gate, whatever its words and the list say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateRuled {
    pub req_id: ReqId,
    pub is_gate: bool,
    pub reason: NonEmptyText,
}

/// Someone who runs the bid said how a requirement enters the score (ADR-0082).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountingRuled {
    pub req_id: ReqId,
    #[serde(flatten)]
    pub counting: Counting,
    pub reason: NonEmptyText,
}

/// Someone who runs the bid says that the AI got something wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoubtRaised {
    pub doubt_id: DoubtId,
    pub req_id: ReqId,
    pub about: AiOutput,
    pub kind: DoubtKind,
    pub note: NonEmptyText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoubtSettled {
    pub doubt_id: DoubtId,
    pub outcome: DoubtOutcome,
    pub reason: NonEmptyText,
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
    /// A date of its own, which an owner could type before ADR-0073. Nothing reads it any more: every open item is
    /// due on the client's submission deadline. The field stays, because stored events hold it.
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
    /// The texts that Final Polish put in the bid, so that each lead sees what changed in their section and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub insertions: Vec<Insertion>,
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
    /// Why there was no win, so that every PC that runs the bid learns from it (FR-109). An outcome from before the
    /// question was asked names nothing, and it keeps the bytes that were signed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<LossReason>,
    /// Days to keep the Work Pack after close, from the organisation's policy (C-15).
    pub retention_days: u32,
}

/// The sequencer moves the tender to a new content key. The key itself travels in key grants
/// beside the event stream, never inside an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEpochRotated {
    pub new_epoch: u32,
    /// PCs that leave the tender here. Each keeps exactly the events in this rotation's past.
    pub removed: BTreeSet<DeviceId>,
}

/// The sequencer passes its role to another Authority device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandOver {
    pub to: DeviceId,
}

/// The writer becomes the sequencer in place of `from`, which leaves the tender. Valid only
/// with the organisation's recovery key. `from` keeps `keep` and its past, and nothing at all
/// when `keep` is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeOver {
    pub from: DeviceId,
    pub keep: Option<EventId>,
    /// Further PCs that leave with the same cut, such as a PC a thief listed after the loss.
    /// Each keeps what `from` keeps.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removed: BTreeSet<DeviceId>,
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

/// A second device confirms a retention shred request once its own clock is past retention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShredConfirmed {
    pub request: EventId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Uuid7;

    fn payload(after: BTreeSet<EventId>, own_prev: Option<EventId>) -> EventPayload {
        EventPayload {
            rules: RULES_VERSION,
            salt: Salt::from_bytes([1; 16]),
            author_key_id: Uuid7::from_parts(1, &[1; 10]).into(),
            office: Role::Authority,
            own_prev,
            after,
            written_at: UtcMillis::new(1_000).unwrap(),
            order: Vec::new(),
            key_commitment: None,
            body: EventBody::TenderSubmitted(TenderSubmitted {}),
        }
    }

    #[test]
    fn links_are_valid_enforces_max_after_and_own_prev_membership() {
        let ids: Vec<EventId> = (0..=MAX_AFTER).map(|i| EventId::from_bytes([u8::try_from(i).unwrap(); 32])).collect();
        let exact: BTreeSet<EventId> = ids[..MAX_AFTER].iter().copied().collect();
        let too_many: BTreeSet<EventId> = ids.iter().copied().collect();
        assert!(payload(exact, None).links_are_valid());
        assert!(!payload(too_many, None).links_are_valid());

        let own = ids[0];
        let other = ids[1];
        assert!(payload(BTreeSet::from([own]), Some(own)).links_are_valid());
        assert!(!payload(BTreeSet::from([other]), Some(own)).links_are_valid());
    }
}
