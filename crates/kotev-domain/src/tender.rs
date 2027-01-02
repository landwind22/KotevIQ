//! The entities a Work Pack shares between key holders, and the value objects they are made of.

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::gates::MandatoryComponents;
use crate::ids::{
    ApprovalId, DeadlineChangeId, DocId, DoubtId, EvidenceId, KeyId, MilestoneId, MissingItemId, OrgId, ReqId,
    SectionId, VersionId, WorkpackId,
};
use crate::learning::LossReason;
use crate::org::Department;
use crate::suggestion::Insertion;
use crate::time::{Deadline, PlainDate, UtcMillis};

/// A page number. Pages start at 1 (rule C-03).
pub type PageNo = NonZeroU32;

/// Text that is not empty once trimmed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NonEmptyText(String);

impl NonEmptyText {
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let trimmed = text.trim();
        if trimmed.is_empty() { Err(DomainError::EmptyText) } else { Ok(Self(trimmed.to_owned())) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NonEmptyText {
    type Error = DomainError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(&text)
    }
}

impl From<NonEmptyText> for String {
    fn from(text: NonEmptyText) -> Self {
        text.0
    }
}

impl fmt::Display for NonEmptyText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A SHA-256 content fingerprint, as 64 lowercase hex characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha256Hex(String);

impl Sha256Hex {
    pub fn parse(hex: &str) -> Result<Self, DomainError> {
        let well_formed = hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if well_formed { Ok(Self(hex.to_owned())) } else { Err(DomainError::MalformedDigest) }
    }

    /// The text form of a raw 32-byte digest. It cannot fail, so hashing code needs no error path.
    pub fn from_digest(digest: [u8; 32]) -> Self {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut hex = String::with_capacity(64);
        for byte in digest {
            hex.push(char::from(HEX[usize::from(byte >> 4)]));
            hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        Self(hex)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Sha256Hex {
    type Error = DomainError;
    fn try_from(hex: String) -> Result<Self, Self::Error> {
        Self::parse(&hex)
    }
}

impl From<Sha256Hex> for String {
    fn from(digest: Sha256Hex) -> Self {
        digest.0
    }
}

/// How much a requirement counts in the readiness score, in thousandths. Always above zero (C-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Weight(NonZeroU32);

impl Weight {
    pub const ONE: Self = Self(NonZeroU32::new(1000).unwrap());
    const TWO: Self = Self(NonZeroU32::new(2000).unwrap());
    const THREE: Self = Self(NonZeroU32::new(3000).unwrap());

    pub fn from_thousandths(thousandths: u32) -> Result<Self, DomainError> {
        NonZeroU32::new(thousandths).map(Self).ok_or(DomainError::WeightNotPositive)
    }

    pub const fn thousandths(self) -> u32 {
        self.0.get()
    }
}

impl Default for Weight {
    fn default() -> Self {
        Self::ONE
    }
}

impl TryFrom<u32> for Weight {
    type Error = DomainError;
    fn try_from(thousandths: u32) -> Result<Self, Self::Error> {
        Self::from_thousandths(thousandths)
    }
}

impl From<Weight> for u32 {
    fn from(weight: Weight) -> Self {
        weight.thousandths()
    }
}

/// How much a requirement counts beside the others: one, two or three times (ADR-0082).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Importance {
    Normal,
    Important,
    /// It may not stand at zero when the bid goes out.
    Critical,
}

impl Importance {
    pub const fn weight(self) -> Weight {
        match self {
            Self::Normal => Weight::ONE,
            Self::Important => Weight::TWO,
            Self::Critical => Weight::THREE,
        }
    }
}

impl From<Weight> for Importance {
    fn from(weight: Weight) -> Self {
        if weight >= Weight::THREE {
            Self::Critical
        } else if weight >= Weight::TWO {
            Self::Important
        } else {
            Self::Normal
        }
    }
}

/// How one requirement enters the score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counting {
    pub importance: Importance,
    /// Whether the tender asks for a document. Without one, the answer alone counts.
    pub needs_document: bool,
    /// A requirement that does not apply to this bid leaves the score and the gates.
    pub applies: bool,
}

/// What one requirement contributes, `A × (1 + r × E) / (1 + r)` (C-05, ADR-0082): the answer counts in full with its
/// document, or when none is needed, and half without it. Nothing counts without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Score {
    Zero,
    Quarter,
    Half,
    Full,
}

impl Score {
    /// The score in quarter points, so sums stay in whole numbers.
    pub const fn quarter_points(self) -> u64 {
        match self {
            Self::Zero => 0,
            Self::Quarter => 1,
            Self::Half => 2,
            Self::Full => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TenderStatus {
    Draft,
    Open,
    WithAuthority,
    Approved,
    Submitted,
    Closed,
    /// Final. The tender key is destroyed and the Work Pack is unreadable.
    Shredded,
}

/// The deadline as the Authority confirmed it. A tender cannot be open without one (C-06).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmedDeadline {
    pub deadline: Deadline,
    pub submission_method: NonEmptyText,
    pub confirmed_by: KeyId,
    pub confirmed_at: UtcMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Won,
    Lost,
    Withdrawn,
    NoBid,
    NoDecision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tender {
    /// The tender's Work Pack, whose ID is the name of the tender's creation event.
    pub tender_id: WorkpackId,
    pub org_id: OrgId,
    pub title: NonEmptyText,
    pub buyer: Option<String>,
    pub reference_no: Option<String>,
    pub jurisdiction: Option<String>,
    pub status: TenderStatus,
    /// A critical tender gets SMS reminders throughout, not only in the last 72 hours (FR-90).
    pub critical: bool,
    pub confirmed: Option<ConfirmedDeadline>,
    pub outcome: Option<Outcome>,
    /// Why there was no win (FR-109).
    pub lost_because: Option<LossReason>,
    pub submitted_at: Option<UtcMillis>,
    pub closed_at: Option<UtcMillis>,
    pub retention_until: Option<UtcMillis>,
    pub shredded_at: Option<UtcMillis>,
    pub key_epoch: u32,
    pub created_at: UtcMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DocKind {
    Main,
    Annex,
    Addendum { addendum_no: u32 },
}

/// The pre-flight check of one file (FR-80).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReadabilityReport {
    pub pages_scanned: u32,
    pub pages_unreadable: u32,
    pub password_protected: bool,
    /// Mean OCR confidence in percent, when OCR ran.
    pub ocr_confidence: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenderDocument {
    pub doc_id: DocId,
    /// The name of a file in the tender pack. Never the name of a file from a key holder's own PC.
    pub file_name: NonEmptyText,
    pub sha256: Sha256Hex,
    pub pages: Option<u32>,
    #[serde(flatten)]
    pub kind: DocKind,
    pub readability: ReadabilityReport,
    pub received_at: UtcMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionStatus {
    NotStarted,
    /// Set only on the owner's own PC. Unpublished work is never synced (FR-86).
    Drafting,
    Published,
    WithAuthority,
    Reviewed,
}

/// One immutable published version of a section (C-07).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionVersion {
    pub version_id: VersionId,
    pub seq: u32,
    pub author_key_id: KeyId,
    pub parent_version_id: Option<VersionId>,
    pub created_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub section_id: SectionId,
    pub department: Department,
    pub owner_key_id: KeyId,
    pub status: SectionStatus,
    pub versions: Vec<SectionVersion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequirementKind {
    Requirement,
    ReturnableDocument,
    FormatRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequirementStatus {
    Extracted,
    Assigned,
    InProgress,
    Met,
    PartlyMet,
    NotMet,
    NotFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceForm {
    /// Paragraphs, tables and strings assembled into one answer.
    Extract,
    /// A reference file attached unchanged, such as a certificate.
    WholeFile,
}

/// A pointer to evidence. It carries a fingerprint and dates, never a path, file name or text (C-19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub evidence_id: EvidenceId,
    pub form: EvidenceForm,
    pub content_hash: Sha256Hex,
    pub doc_date: Option<PlainDate>,
    pub expires_on: Option<PlainDate>,
}

impl EvidenceRef {
    /// A document is valid through its expiry date and expired from the next day.
    pub fn is_expired(&self, today: PlainDate) -> bool {
        self.expires_on.is_some_and(|expires_on| expires_on < today)
    }
}

/// Why a requirement no longer applies. Superseded rows are kept, never deleted (C-16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Supersession {
    ReplacedBy(ReqId),
    Withdrawn,
    /// The Authority found that the tender does not ask for it (FR-107).
    Struck,
}

/// Something the AI wrote that a person can call wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiOutput {
    /// The requirement as it was read from the tender.
    Reading,
    /// The text that went into the bid with the last release.
    InsertedText { accepted_at: UtcMillis },
}

/// What somebody says is wrong with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoubtKind {
    /// The source says nothing of the kind.
    NotInSource,
    /// Words or numbers differ from the source.
    WrongWords,
    /// The words are right, and the meaning drawn from them is not.
    WrongMeaning,
    /// The source is out of date, or nobody can rely on it.
    WeakSource,
}

/// How binding a requirement is, as the Authority read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Binding {
    /// The buyer rejects a bid without it.
    Gate,
    /// It counts in the score.
    Required,
    /// The tender only recommends it.
    Optional,
}

/// What the Authority found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DoubtOutcome {
    /// The AI was right.
    Stands,
    /// The tender says something else. The corrected words become a new requirement, so no answer to the old ones
    /// counts for them.
    Corrected {
        req_id: ReqId,
        quote: NonEmptyText,
        binding: Binding,
    },
    Struck,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoubtSettlement {
    pub outcome: DoubtOutcome,
    pub reason: NonEmptyText,
    pub settled_by: KeyId,
    pub settled_at: UtcMillis,
}

/// Someone who runs the bid says that the AI got something wrong (FR-107).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doubt {
    pub doubt_id: DoubtId,
    pub req_id: ReqId,
    pub about: AiOutput,
    pub kind: DoubtKind,
    pub note: NonEmptyText,
    pub raised_by: KeyId,
    pub raised_at: UtcMillis,
    pub settled: Option<DoubtSettlement>,
}

/// What the lead of a section claimed for one requirement with a draft. A later claim stands beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadClaim {
    pub req_id: ReqId,
    pub version_id: VersionId,
    pub status: RequirementStatus,
}

/// The latest draft of a section at one moment, and what its lead claimed for one requirement by then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadDraft {
    pub version_id: VersionId,
    pub status: Option<RequirementStatus>,
}

/// The section that a requirement stood in when somebody changed the bid there, and what its lead had given by then.
/// It is written down with the change, so nothing that happens later alters it (ADR-0075).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadInput {
    pub section_id: SectionId,
    /// None when the section had no draft yet.
    pub draft: Option<LeadDraft>,
}

/// A change that somebody who runs the bid made by hand, as it was made. A later change never replaces it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandChange {
    pub req_id: ReqId,
    pub what: HandChangeKind,
    /// None for a move, which asks for none.
    pub reason: Option<NonEmptyText>,
    pub lead: LeadInput,
    pub changed_by: KeyId,
    pub changed_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HandChangeKind {
    StatusSet {
        from: RequirementStatus,
        to: RequirementStatus,
    },
    ItemWaived {
        brief: NonEmptyText,
        /// The lead had asked for the document by then.
        was_requested: bool,
    },
    GateSet {
        was_gate: bool,
        is_gate: bool,
    },
    /// The requirement went to another section, and the status that the old one had claimed went with nobody.
    Moved {
        to: SectionId,
        dropped: RequirementStatus,
    },
    /// The requirement was read wrong. These are the words that took its place.
    ReadingCorrected {
        to: NonEmptyText,
        was: Binding,
        binding: Binding,
    },
    ReadingStruck,
    CountingSet {
        from: Counting,
        to: Counting,
    },
}

/// Someone who runs the bid said how a requirement enters the score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountingRuling {
    pub counting: Counting,
    pub reason: NonEmptyText,
    pub ruled_by: KeyId,
    /// Nobody else changes what the Authority said (C-10).
    pub by_authority: bool,
    /// The clause got new words, or turned into a mandatory gate, after this was said. The rest of it is as the clause
    /// reads.
    pub importance_only: bool,
    pub ruled_at: UtcMillis,
}

impl CountingRuling {
    /// Which of two rulings goes on when one new clause takes the place of two old ones. Nobody else lifts what the
    /// Authority said (C-10).
    pub(crate) fn outranks(&self, other: &Self) -> bool {
        let rank = |ruling: &Self| (ruling.by_authority, ruling.counting.importance);
        rank(self) > rank(other)
    }
}

/// Someone who runs the bid read the clause and said whether it is a mandatory gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateRuling {
    pub is_gate: bool,
    pub reason: NonEmptyText,
    pub ruled_by: KeyId,
    pub ruled_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirement {
    pub req_id: ReqId,
    pub doc_id: DocId,
    /// The section that owns the requirement.
    pub section_id: SectionId,
    /// Other sections that can read it when it fits two departments (UC-01).
    pub shared_with: BTreeSet<SectionId>,
    pub clause_ref: Option<String>,
    pub page: PageNo,
    /// The requirement as the tender words it, verbatim.
    pub quote: NonEmptyText,
    pub kind: RequirementKind,
    /// The tender words it as an obligation ("shall", "must").
    pub mandatory: bool,
    /// The tender says that failing it disqualifies the bid.
    pub pass_fail: bool,
    /// What the AI read here before somebody corrected it, the oldest first (FR-107).
    pub read_before: Vec<NonEmptyText>,
    /// The component on the Authority's list that the clause names.
    pub listed_as: Option<NonEmptyText>,
    /// Stands above the two facts before it.
    pub gate_ruling: Option<GateRuling>,
    pub condition: Option<String>,
    pub weight: Weight,
    pub counting_ruling: Option<CountingRuling>,
    pub confidence: Option<Confidence>,
    pub status: RequirementStatus,
    /// The Authority's logged reason for a status that evidence does not support (C-04).
    pub override_reason: Option<NonEmptyText>,
    pub evidence: Vec<EvidenceRef>,
    pub superseded: Option<Supersession>,
    pub extracted_at: UtcMillis,
}

impl Requirement {
    pub fn is_live(&self) -> bool {
        self.superseded.is_none()
    }

    pub fn has_valid_evidence(&self, today: PlainDate) -> bool {
        self.evidence.iter().any(|e| !e.is_expired(today))
    }

    /// The readiness score of this requirement on a given day (C-04, C-05).
    /// "Met" counts in full only with unexpired evidence or the Authority's logged reason, unless the tender asks for no
    /// document.
    pub fn score(&self, today: PlainDate) -> Score {
        match (self.status, self.is_proven(today)) {
            (RequirementStatus::Met, true) => Score::Full,
            (RequirementStatus::Met, false) | (RequirementStatus::PartlyMet, true) => Score::Half,
            (RequirementStatus::PartlyMet, false) => Score::Quarter,
            _ => Score::Zero,
        }
    }

    /// Whether nothing is missing beside the answer.
    pub fn is_proven(&self, today: PlainDate) -> bool {
        self.override_reason.is_some() || !self.needs_document() || self.has_valid_evidence(today)
    }

    /// New words of a clause keep its importance, with who said it and why. The rest somebody has to read again.
    pub(crate) fn keep_importance(&mut self, ruling: CountingRuling) {
        let counting = self.as_read(ruling.counting.importance);
        self.weight = counting.importance.weight();
        self.counting_ruling = Some(CountingRuling { counting, importance_only: true, ..ruling });
    }

    /// Changes what makes it a mandatory gate. A clause that turns into one can lose the bid from now on, so only its
    /// importance goes on. Whether it applies, and needs a document, the Authority has to say of the gate (C-10).
    pub(crate) fn change_gate(&mut self, change: impl FnOnce(&mut Self)) {
        let was_gate = self.is_gate();
        change(self);
        if !was_gate && self.is_gate() {
            self.ease_no_more();
        }
    }

    /// Takes back whatever somebody said of its count, except the importance.
    pub(crate) fn ease_no_more(&mut self) {
        if let Some(ruling) = self.counting_ruling.take() {
            self.keep_importance(ruling);
        }
    }

    /// Whether the score waits for a document. A rule about the format has none to show, unless it can lose the bid.
    pub fn needs_document(&self) -> bool {
        self.counting().needs_document
    }

    /// Whether it is part of this bid at all.
    pub fn applies(&self) -> bool {
        self.counting().applies
    }

    pub fn counting(&self) -> Counting {
        let importance = self.weight.into();
        match &self.counting_ruling {
            Some(ruling) if !ruling.importance_only => Counting { importance, ..ruling.counting },
            _ => self.as_read(importance),
        }
    }

    /// Whether the Authority left it out of the bid, or freed it of a document that it would ask for.
    pub(crate) fn is_eased_by_authority(&self) -> bool {
        let (counting, read) = (self.counting(), self.as_read(Importance::Normal));
        self.counting_ruling.as_ref().is_some_and(|ruling| ruling.by_authority)
            && (!counting.applies || read.needs_document && !counting.needs_document)
    }

    /// How it counts with this importance when nobody has said more of it.
    pub(crate) fn as_read(&self, importance: Importance) -> Counting {
        let needs_document = self.is_gate() || self.kind != RequirementKind::FormatRule;
        Counting { importance, needs_document, applies: true }
    }

    /// Whether it is a mandatory gate: open, it can lose the bid on its own (FR-41).
    pub fn is_gate(&self) -> bool {
        self.gate_ruling.as_ref().map_or(self.pass_fail || self.listed_as.is_some(), |ruling| ruling.is_gate)
    }

    /// The component of the list that these words name, or the words that somebody corrected. Better words for the same
    /// clause take no gate away. The Authority can, with a reason.
    pub(crate) fn named_by(&self, components: &MandatoryComponents) -> Option<NonEmptyText> {
        self.wordings().find_map(|words| components.named_in(words)).cloned()
    }

    /// Whether a person read it again and put these words in the place of others.
    pub(crate) fn is_corrected(&self) -> bool {
        !self.read_before.is_empty()
    }

    /// The words of the clause, and those that they replaced.
    pub fn wordings(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.quote).chain(&self.read_before).map(NonEmptyText::as_str)
    }

    /// The ruling that new words of the clause keep. A clause that somebody made a gate stays one. A gate that the
    /// Authority took away does not stay away: the new words may ask for it.
    pub(crate) fn gate_for_new_words(&self) -> Option<GateRuling> {
        self.gate_ruling.clone().filter(|ruling| ruling.is_gate)
    }

    /// How the tender was read to bind the bidder, before any ruling.
    pub fn read_as(&self) -> Binding {
        match (self.pass_fail, self.mandatory) {
            (true, _) => Binding::Gate,
            (false, true) => Binding::Required,
            (false, false) => Binding::Optional,
        }
    }

    /// Whether it enters the score. What the tender only asks for with "should" does not (FR-40), nor what does not apply
    /// to this bid.
    pub fn counts(&self) -> bool {
        self.binds() && self.applies()
    }

    /// Whether this bid still has to answer it: no other words took its place, and it applies.
    pub fn is_asked(&self) -> bool {
        self.is_live() && self.applies()
    }

    /// Whether this bid still has to show a document for it.
    pub fn asks_for_document(&self) -> bool {
        self.is_asked() && self.needs_document()
    }

    /// Whether the tender asks for it with "shall", or it is a gate.
    pub fn binds(&self) -> bool {
        self.mandatory || self.is_gate()
    }

    /// An open gate blocks the tender whatever the percentage (FR-41).
    pub fn blocks_gate(&self, today: PlainDate) -> bool {
        self.is_asked() && self.is_gate() && self.score(today) != Score::Full
    }

    /// Whether it holds the release on its own, whatever the percentage: an open gate, or a critical requirement that
    /// nobody has begun to meet (ADR-0082).
    pub fn holds_release(&self, today: PlainDate) -> bool {
        let is_critical = Importance::from(self.weight) == Importance::Critical;
        self.blocks_gate(today) || is_critical && self.is_live() && self.counts() && self.score(today) == Score::Zero
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MissingItemStatus {
    Open,
    Requested,
    /// The real file is in hand and attached.
    Resolved {
        resolved_at: UtcMillis,
        evidence: EvidenceRef,
    },
    /// The Authority accepted the gap, with a logged reason.
    Waived {
        reason: NonEmptyText,
        waived_by: KeyId,
    },
}

impl MissingItemStatus {
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Open | Self::Requested)
    }
}

/// One entry on the missing-document list. It stays missing until the real file is attached (FR-15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingItem {
    pub item_id: MissingItemId,
    pub req_id: ReqId,
    pub brief: NonEmptyText,
    pub required_format: Option<String>,
    pub standard_ref: Option<String>,
    pub source_hint: Option<String>,
    pub owner_key_id: KeyId,
    #[serde(flatten)]
    pub status: MissingItemStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    InApp,
    Os,
    Ics,
    Email,
    Push,
    Sms,
}

impl Channel {
    /// Channels that leave the app carry only the three allowed fields (C-12).
    pub fn is_external(self) -> bool {
        !matches!(self, Self::InApp | Self::Os)
    }
}

/// An internal milestone the Authority sets, such as "draft ready 7 days before".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub milestone_id: MilestoneId,
    pub name: NonEmptyText,
    pub due_at: UtcMillis,
    pub channels: BTreeSet<Channel>,
}

/// Every deadline change is logged (C-18).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadlineChange {
    pub change_id: DeadlineChangeId,
    pub old: Deadline,
    pub new: Deadline,
    pub source_doc_id: Option<DocId>,
    pub changed_by: KeyId,
    pub changed_at: UtcMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    TrackedDocx,
    Pdf,
    ChangeLog,
    ComplianceMatrix,
    AssemblyChecklist,
    Attachment,
}

/// One file of the output pack produced on Approve (FR-36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputFile {
    pub kind: OutputKind,
    pub sha256: Sha256Hex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDecision {
    Accepted,
    Rejected,
    Corrected,
}

/// One release round. The Authority imports the combined draft, polishes it and approves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub approval_id: ApprovalId,
    pub round: u32,
    pub approved_by: KeyId,
    pub imported_at: UtcMillis,
    pub approved_at: UtcMillis,
    pub change_count: u32,
    /// Blocking gaps the Authority knowingly released with (UC-09).
    pub acknowledged_gaps: BTreeSet<ReqId>,
    pub outputs: Vec<OutputFile>,
    /// Read it only where [`Self::lists_insertions`] says so.
    pub insertions: Vec<Insertion>,
    /// The section that the clause of each insertion stood in at the release. It can move once the bid is sent back.
    pub inserted_in: std::collections::BTreeMap<ReqId, SectionId>,
    pub reviews: std::collections::BTreeMap<SectionId, ReviewDecision>,
}

impl Approval {
    /// The insertions that the lead of `section_id` was asked about.
    pub fn insertions_of(&self, section_id: SectionId) -> impl Iterator<Item = &Insertion> {
        self.insertions.iter().filter(move |made| self.inserted_in.get(&made.req_id) == Some(&section_id))
    }

    /// A release from before the event carried its insertions says only how many there are.
    pub fn lists_insertions(&self) -> bool {
        usize::try_from(self.change_count) == Ok(self.insertions.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Uuid7;

    fn date(text: &str) -> PlainDate {
        text.parse().unwrap()
    }

    fn evidence(expires_on: Option<&str>) -> EvidenceRef {
        EvidenceRef {
            evidence_id: Uuid7::from_parts(1, &[1; 10]).into(),
            form: EvidenceForm::WholeFile,
            content_hash: Sha256Hex::parse(&"ab".repeat(32)).unwrap(),
            doc_date: None,
            expires_on: expires_on.map(date),
        }
    }

    fn requirement(status: RequirementStatus, evidence: Vec<EvidenceRef>) -> Requirement {
        Requirement {
            req_id: Uuid7::from_parts(2, &[2; 10]).into(),
            doc_id: Uuid7::from_parts(3, &[3; 10]).into(),
            section_id: Uuid7::from_parts(4, &[4; 10]).into(),
            shared_with: BTreeSet::new(),
            clause_ref: Some("4.2.1".into()),
            page: PageNo::MIN,
            quote: NonEmptyText::new("The bidder shall hold ISO 14001.").unwrap(),
            kind: RequirementKind::Requirement,
            mandatory: true,
            pass_fail: true,
            read_before: Vec::new(),
            listed_as: None,
            gate_ruling: None,
            condition: None,
            weight: Weight::ONE,
            counting_ruling: None,
            confidence: Some(Confidence::High),
            status,
            override_reason: None,
            evidence,
            superseded: None,
            extracted_at: UtcMillis::new(0).unwrap(),
        }
    }

    #[test]
    fn c_03_a_page_number_cannot_be_zero() {
        assert!(serde_json::from_str::<PageNo>("0").is_err());
        assert_eq!(serde_json::from_str::<PageNo>("1").unwrap(), PageNo::MIN);
    }

    #[test]
    fn c_05_a_weight_must_be_above_zero() {
        assert_eq!(Weight::from_thousandths(0), Err(DomainError::WeightNotPositive));
        assert!(serde_json::from_str::<Weight>("0").is_err());
        assert_eq!(serde_json::from_str::<Weight>("2500").unwrap().thousandths(), 2500);
    }

    #[test]
    fn text_fields_are_trimmed_and_never_empty() {
        assert_eq!(NonEmptyText::new("   "), Err(DomainError::EmptyText));
        assert_eq!(NonEmptyText::new("  HSE plan ").unwrap().as_str(), "HSE plan");
        assert!(serde_json::from_str::<NonEmptyText>("\"\"").is_err());
    }

    #[test]
    fn a_fingerprint_built_from_a_digest_is_well_formed() {
        let mut digest = [0u8; 32];
        digest[0] = 0xab;
        digest[31] = 0x0f;
        let fingerprint = Sha256Hex::from_digest(digest);
        assert_eq!(Sha256Hex::parse(fingerprint.as_str()), Ok(fingerprint.clone()));
        assert!(fingerprint.as_str().starts_with("ab00") && fingerprint.as_str().ends_with("000f"));
    }

    #[test]
    fn a_fingerprint_is_64_lowercase_hex_characters() {
        assert!(Sha256Hex::parse(&"0f".repeat(32)).is_ok());
        assert_eq!(Sha256Hex::parse(&"0F".repeat(32)), Err(DomainError::MalformedDigest));
        assert_eq!(Sha256Hex::parse("abc"), Err(DomainError::MalformedDigest));
    }

    #[test]
    fn c_04_met_without_evidence_scores_half() {
        let claimed = requirement(RequirementStatus::Met, vec![]);
        assert_eq!(claimed.score(date("2027-01-10")), Score::Half);
    }

    #[test]
    fn c_04_met_with_only_expired_evidence_scores_half() {
        let req = requirement(RequirementStatus::Met, vec![evidence(Some("2027-01-09"))]);
        assert_eq!(req.score(date("2027-01-09")), Score::Full);
        assert_eq!(req.score(date("2027-01-10")), Score::Half);
    }

    #[test]
    fn c_04_one_unexpired_document_is_enough() {
        let req = requirement(RequirementStatus::Met, vec![evidence(Some("2020-01-01")), evidence(None)]);
        assert_eq!(req.score(date("2027-01-10")), Score::Full);
    }

    #[test]
    fn c_04_the_authority_reason_stands_in_for_evidence() {
        let mut req = requirement(RequirementStatus::Met, vec![]);
        req.override_reason = Some(NonEmptyText::new("Certificate renewal confirmed by the registrar").unwrap());
        assert_eq!(req.score(date("2027-01-10")), Score::Full);
    }

    #[test]
    fn c_05_partly_met_counts_half_as_much_as_met_and_everything_else_zero() {
        let today = date("2027-01-10");
        assert_eq!(requirement(RequirementStatus::PartlyMet, vec![]).score(today), Score::Quarter);
        assert_eq!(requirement(RequirementStatus::PartlyMet, vec![evidence(None)]).score(today), Score::Half);
        for status in [
            RequirementStatus::Extracted,
            RequirementStatus::Assigned,
            RequirementStatus::InProgress,
            RequirementStatus::NotMet,
            RequirementStatus::NotFound,
        ] {
            assert_eq!(requirement(status, vec![evidence(None)]).score(today), Score::Zero);
        }
    }

    #[test]
    fn fr_41_an_unmet_pass_fail_requirement_blocks_the_gate() {
        let today = date("2027-01-10");
        assert!(requirement(RequirementStatus::PartlyMet, vec![evidence(None)]).blocks_gate(today));
        assert!(requirement(RequirementStatus::Met, vec![]).blocks_gate(today));
        assert!(!requirement(RequirementStatus::Met, vec![evidence(None)]).blocks_gate(today));
    }

    #[test]
    fn fr_41_a_listed_component_is_a_gate_and_a_ruling_stands_above_the_tender_and_the_list() {
        let today = date("2027-03-01");
        let mut req = requirement(RequirementStatus::NotMet, vec![]);
        (req.mandatory, req.pass_fail) = (false, false);
        assert!(!req.counts() && !req.blocks_gate(today));
        let listed = NonEmptyText::new("Tax clearance").unwrap();
        req.listed_as = Some(listed.clone());
        assert!(req.counts() && req.blocks_gate(today), "it counts although the tender only says should");
        for is_gate in [false, true] {
            let ruled_at = req.extracted_at;
            let ruling = GateRuling {
                is_gate,
                reason: listed.clone(),
                ruled_by: Uuid7::from_parts(5, &[5; 10]).into(),
                ruled_at,
            };
            for (pass_fail, listed_as) in [(true, Some(listed.clone())), (false, None)] {
                let ruled = Requirement { gate_ruling: Some(ruling.clone()), pass_fail, listed_as, ..req.clone() };
                assert_eq!((ruled.is_gate(), ruled.blocks_gate(today)), (is_gate, is_gate));
            }
        }
    }

    #[test]
    fn fr_41_only_live_pass_fail_requirements_can_block() {
        let today = date("2027-01-10");
        let mut weighted_only = requirement(RequirementStatus::NotMet, vec![]);
        weighted_only.pass_fail = false;
        assert!(!weighted_only.blocks_gate(today));

        let mut withdrawn = requirement(RequirementStatus::NotMet, vec![]);
        withdrawn.superseded = Some(Supersession::Withdrawn);
        assert!(!withdrawn.blocks_gate(today));
    }

    #[test]
    fn c_12_only_in_app_and_desktop_channels_stay_inside_the_app() {
        let external: Vec<_> = [Channel::InApp, Channel::Os, Channel::Ics, Channel::Email, Channel::Push, Channel::Sms]
            .into_iter()
            .filter(|c| c.is_external())
            .collect();
        assert_eq!(external, [Channel::Ics, Channel::Email, Channel::Push, Channel::Sms]);
    }

    #[test]
    fn a_tender_document_serialises_its_kind_inline() {
        let doc = TenderDocument {
            doc_id: Uuid7::from_parts(9, &[9; 10]).into(),
            file_name: NonEmptyText::new("Addendum 2.pdf").unwrap(),
            sha256: Sha256Hex::parse(&"cd".repeat(32)).unwrap(),
            pages: Some(4),
            kind: DocKind::Addendum { addendum_no: 2 },
            readability: ReadabilityReport::default(),
            received_at: UtcMillis::new(5).unwrap(),
        };
        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(json["kind"], "addendum");
        assert_eq!(json["addendum_no"], 2);
        assert_eq!(serde_json::from_value::<TenderDocument>(json).unwrap(), doc);
    }

    fn ruled(req: Requirement, needs_document: bool, applies: bool, by_authority: bool) -> Requirement {
        let counting = Counting { importance: Importance::Normal, needs_document, applies };
        let ruling = CountingRuling {
            counting,
            reason: NonEmptyText::new("Lot 2 only").unwrap(),
            ruled_by: Uuid7::from_parts(9, &[9; 10]).into(),
            by_authority,
            importance_only: false,
            ruled_at: UtcMillis::new(0).unwrap(),
        };
        Requirement { counting_ruling: Some(ruling), ..req }
    }

    #[test]
    fn fr_40_an_answer_counts_in_full_when_no_document_is_asked_for() {
        let today = date("2027-01-10");
        let plain = |status| Requirement { pass_fail: false, ..requirement(status, vec![]) };
        assert_eq!(ruled(plain(RequirementStatus::Met), false, true, false).score(today), Score::Full);
        assert_eq!(ruled(plain(RequirementStatus::PartlyMet), false, true, false).score(today), Score::Half);
        assert_eq!(ruled(plain(RequirementStatus::NotMet), false, true, false).score(today), Score::Zero);
        let format = Requirement { kind: RequirementKind::FormatRule, ..plain(RequirementStatus::Met) };
        assert_eq!(format.score(today), Score::Full, "a page limit has no document to show");
        assert_eq!(Requirement { pass_fail: true, ..format }.score(today), Score::Half, "one that loses the bid has");
    }

    #[test]
    fn c_10_a_ruling_eases_a_gate_only_when_it_was_said_of_the_gate() {
        let today = date("2027-01-10");
        let plain = Requirement { pass_fail: false, ..requirement(RequirementStatus::Met, vec![]) };
        let turn_into_a_gate = |req: &mut Requirement| req.change_gate(|req| req.pass_fail = true);
        for (needs_document, applies) in [(false, true), (true, false)] {
            let mut req = ruled(plain.clone(), needs_document, applies, true);
            turn_into_a_gate(&mut req);
            assert!(req.counts() && req.blocks_gate(today), "it was said before the clause was a gate");
            let mut gate = ruled(req, needs_document, applies, true);
            turn_into_a_gate(&mut gate);
            assert!(!gate.blocks_gate(today), "it was a gate already, so what was said of it stands");
        }
    }

    #[test]
    fn weight_display_counting_outranks_keep_importance_asks_for_document_and_approval_insertions() {
        assert_eq!(u32::from(Weight::from_thousandths(2_500).unwrap()), 2_500);
        assert_eq!(NonEmptyText::new("HSE plan").unwrap().to_string(), "HSE plan");

        let ruling_of = |by_authority, importance, needs_document, applies| CountingRuling {
            counting: Counting { importance, needs_document, applies },
            reason: NonEmptyText::new("Reviewed").unwrap(),
            ruled_by: Uuid7::from_parts(9, &[9; 10]).into(),
            by_authority,
            importance_only: false,
            ruled_at: UtcMillis::new(0).unwrap(),
        };
        assert!(ruling_of(true, Importance::Normal, true, true).outranks(&ruling_of(
            false,
            Importance::Critical,
            true,
            true
        )));
        assert!(!ruling_of(false, Importance::Critical, true, true).outranks(&ruling_of(
            true,
            Importance::Normal,
            true,
            true
        )));
        assert!(ruling_of(true, Importance::Critical, true, true).outranks(&ruling_of(
            true,
            Importance::Normal,
            true,
            true
        )));
        assert!(!ruling_of(true, Importance::Important, true, true).outranks(&ruling_of(
            true,
            Importance::Important,
            true,
            true
        )));

        let mut req = Requirement { pass_fail: false, ..requirement(RequirementStatus::Met, vec![]) };
        req.keep_importance(ruling_of(true, Importance::Important, false, false));
        assert_eq!(req.weight, Importance::Important.weight());
        let kept = req.counting_ruling.as_ref().unwrap();
        assert!(kept.importance_only);
        assert_eq!(kept.counting, Counting { importance: Importance::Important, needs_document: true, applies: true });

        let mut overridden =
            ruled(Requirement { pass_fail: false, ..requirement(RequirementStatus::Met, vec![]) }, false, true, true);
        overridden.weight = Importance::Critical.weight();
        assert_eq!(
            overridden.counting(),
            Counting { importance: Importance::Critical, needs_document: false, applies: true }
        );

        let plain = Requirement { pass_fail: false, ..requirement(RequirementStatus::Met, vec![]) };
        assert!(plain.asks_for_document());
        assert!(!ruled(plain.clone(), false, true, false).asks_for_document());
        let mut withdrawn = plain.clone();
        withdrawn.superseded = Some(Supersession::Withdrawn);
        assert!(!withdrawn.asks_for_document());
        assert!(!ruled(withdrawn, false, true, false).asks_for_document());

        let sec_a: SectionId = Uuid7::from_parts(10, &[10; 10]).into();
        let sec_b: SectionId = Uuid7::from_parts(11, &[11; 10]).into();
        let req_a: ReqId = Uuid7::from_parts(12, &[12; 10]).into();
        let req_b: ReqId = Uuid7::from_parts(13, &[13; 10]).into();
        let ins_a = Insertion {
            req_id: req_a,
            text: NonEmptyText::new("Answer A").unwrap(),
            origin: crate::suggestion::Origin::OwnRecord,
            reason: None,
            accepted_at: UtcMillis::new(1).unwrap(),
            lead: None,
        };
        let ins_b = Insertion { req_id: req_b, text: NonEmptyText::new("Answer B").unwrap(), ..ins_a.clone() };
        let mut approval = Approval {
            approval_id: Uuid7::from_parts(14, &[14; 10]).into(),
            round: 1,
            approved_by: Uuid7::from_parts(15, &[15; 10]).into(),
            imported_at: UtcMillis::new(0).unwrap(),
            approved_at: UtcMillis::new(2).unwrap(),
            change_count: 2,
            acknowledged_gaps: BTreeSet::new(),
            outputs: Vec::new(),
            insertions: vec![ins_a.clone(), ins_b.clone()],
            inserted_in: [(req_a, sec_a), (req_b, sec_b)].into_iter().collect(),
            reviews: std::collections::BTreeMap::new(),
        };
        assert_eq!(approval.insertions_of(sec_a).collect::<Vec<_>>(), vec![&ins_a]);
        assert_eq!(approval.insertions_of(sec_b).collect::<Vec<_>>(), vec![&ins_b]);
        assert!(approval.lists_insertions());
        approval.change_count = 3;
        assert!(!approval.lists_insertions());
    }
}
