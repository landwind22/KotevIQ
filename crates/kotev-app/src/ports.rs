//! Ports: everything the application needs from the outside world, as traits.
//!
//! Adapters implement these at the edge. Ports are synchronous on purpose: a command runs
//! inside one `SQLite` transaction on one writer, and the shell moves slow calls onto a
//! blocking thread. That keeps every use case testable without an async runtime.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use kotev_domain::audit::{AuditEntry, AuditRecord};
use kotev_domain::event::{Draft, RecordedEvent};
use kotev_domain::fold::Fold;
use kotev_domain::ids::{DeviceId, DocId, EventId, KeyId, ReqId, Salt, SectionId, Uuid7, VersionId, WorkpackId};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::policy::OrgPolicy;
use kotev_domain::readiness::{ScoreChange, TenderReadiness};
use kotev_domain::state::TenderState;
use kotev_domain::tender::{Channel, PageNo, ReadabilityReport, Sha256Hex};
use kotev_domain::time::UtcMillis;
use thiserror::Error;

/// What went wrong at a port. The context is a fixed string chosen by the adapter's author,
/// so a port error can never carry a path, a file name or document text into a log or the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{kind}: {context}")]
pub struct PortError {
    pub kind: PortErrorKind,
    pub context: &'static str,
}

impl PortError {
    pub const fn new(kind: PortErrorKind, context: &'static str) -> Self {
        Self { kind, context }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortErrorKind {
    /// The resource cannot be reached now. Retrying later may work.
    Unavailable,
    /// The write lost to a rule the store enforces, such as an immutable row.
    Conflict,
    /// Stored or received data failed a check: a signature, a hash, a schema.
    Corrupt,
    /// The operating system, a policy or a licence refused.
    Denied,
    NotFound,
    /// The input is not something this adapter accepts.
    Invalid,
}

impl fmt::Display for PortErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "unavailable",
            Self::Conflict => "conflict",
            Self::Corrupt => "corrupt",
            Self::Denied => "denied",
            Self::NotFound => "not found",
            Self::Invalid => "invalid",
        })
    }
}

pub type PortResult<T> = Result<T, PortError>;

pub trait Clock: Send + Sync {
    fn now(&self) -> UtcMillis;
}

pub trait IdGenerator: Send + Sync {
    fn next(&self) -> Uuid7;
    /// Sixteen fresh random bytes for an event's payload.
    fn salt(&self) -> PortResult<Salt>;
}

/// Names events by their content, so one name never carries two contents. The real one is
/// SHA-256 in `kotev-crypto`; the domain holds names and never makes one.
pub trait EventNames: Send + Sync {
    /// The one name `draft` can have: a hash over its Work Pack, its key epoch, its author
    /// device and the exact bytes of its payload.
    fn event_id(&self, draft: &Draft) -> EventId;

    fn name(&self, draft: Draft) -> RecordedEvent {
        let event_id = self.event_id(&draft);
        draft.named(event_id)
    }

    /// Names an event that opens a Work Pack. The Work Pack's ID is the event's name under
    /// [`WorkpackId::ZERO`]; the event is then named again inside that Work Pack.
    fn name_creation(&self, mut draft: Draft) -> RecordedEvent {
        draft.workpack_id = WorkpackId::ZERO;
        draft.workpack_id = WorkpackId::from_bytes(self.event_id(&draft).to_bytes());
        self.name(draft)
    }
}

pub trait Digest: Send + Sync {
    fn sha256(&self, bytes: &[u8]) -> Sha256Hex;
}

/// Everything one command writes, applied in a single transaction or not at all.
#[derive(Debug, Clone, Copy)]
pub struct Commit<'a> {
    pub workpack_id: WorkpackId,
    /// Events to append. The store skips any `event_id` it already holds for this Work Pack,
    /// except that it takes a copy the recovery key attested over one held without it.
    pub new_events: &'a [RecordedEvent],
    /// True for events written on this PC: each also gets an outbox row for upload.
    pub upload: bool,
    /// The fold of everything the Work Pack holds after these events. The store rewrites the
    /// tender's read models from it. Its `shredded` is the only proof a store purges on; see
    /// [`WorkPackStore::commit`].
    pub fold: &'a Fold,
    pub readiness: &'a TenderReadiness,
    /// Why the score moved since the last one that the store kept.
    pub change: Option<ScoreChange>,
    pub audit: &'a [AuditEntry],
    /// This PC's clock now. A new event keeps it as the moment this PC first held it.
    pub held_at: UtcMillis,
    /// The page texts of a document that one of these events adds.
    pub pages: Option<TenderPages<'a>>,
}

/// One tender page stored locally with its OCR provenance. Stays on this PC and never syncs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTenderPage {
    pub number: u32,
    pub text: String,
    pub ocr_used: bool,
    pub ocr_confidence: Option<u8>,
    pub page_kind: PageKind,
    pub blocks_json: Option<String>,
}

/// Document-level OCR/parsing provenance committed atomically with a tender document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenderOcrRun {
    pub run_id: Uuid7,
    pub doc_sha256: Sha256Hex,
    pub engine: String,
    pub model_manifest_sha256: Option<Sha256Hex>,
    pub languages: Vec<String>,
    pub pages_total: u32,
    pub pages_ocr: u32,
    pub mean_confidence: Option<u8>,
    pub min_confidence: Option<u8>,
    pub created_at: UtcMillis,
}

/// Persisted extraction review flags and detected critical fields for one requirement. Local only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRequirementReview {
    pub req_id: ReqId,
    pub reasons: Vec<String>,
    pub critical_fields_json: String,
}

/// Local-only document artifacts committed atomically alongside `DocumentAdded`. Never syncs.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalDocumentArtifacts<'a> {
    pub pages: &'a [StoredTenderPage],
    pub ocr_run: Option<&'a TenderOcrRun>,
    pub reviews: &'a [StoredRequirementReview],
    pub source_path: Option<&'a str>,
}

/// The texts and local provenance of a tender document by page number. Never syncs.
#[derive(Debug, Clone, Copy)]
pub struct TenderPages<'a> {
    pub doc_id: DocId,
    pub pages: &'a [StoredTenderPage],
    pub ocr_run: Option<&'a TenderOcrRun>,
    pub reviews: &'a [StoredRequirementReview],
    pub source_path: Option<(&'a str, &'a Sha256Hex)>,
}

/// What stays of a Work Pack once its tender was shredded on this PC: its ID, which is the
/// tender's, and a time, so the app can say the tender was shredded. Nothing of its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tombstone {
    pub shredded_at: UtcMillis,
}

/// A score as the store keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedScore {
    pub at: UtcMillis,
    pub all_bp: u16,
    /// Without the mandatory gates. None when nothing else counted.
    pub others_bp: Option<u16>,
}

/// The local event store, its outbox and the read models, in one encrypted file.
pub trait WorkPackStore: Send + Sync {
    /// Every event held for a Work Pack, in any order.
    fn events(&self, workpack_id: WorkpackId) -> PortResult<Vec<RecordedEvent>>;
    /// Writes one command's events, outbox rows, read models and audit entries together.
    ///
    /// Shredding removes the tender from the PC (FR-23, FR-88). When the committed fold carries
    /// a `Shredded` proof and none of the Work Pack's events waits in the outbox, the same transaction
    /// deletes everything held for the Work Pack: its events, its read models, and in the
    /// encrypted store its content keys and section files too. Only a tombstone stays. While
    /// events still wait to be uploaded the purge waits with them, because the shred event
    /// itself has to leave first. Any later commit of the Work Pack then carries it out.
    fn commit(&self, commit: Commit<'_>) -> PortResult<()>;
    /// The last score that the store keeps of this tender. None without one, or when the model of today did not make it:
    /// nobody can compare the two.
    fn last_score(&self, _workpack_id: WorkpackId) -> PortResult<Option<SavedScore>> {
        Ok(None)
    }
    /// When this PC first held each event of the Work Pack, by its own clock. A later copy of
    /// an event never moves it.
    fn first_held(&self, workpack_id: WorkpackId) -> PortResult<BTreeMap<EventId, UtcMillis>>;

    /// The names of the events held for a Work Pack.
    fn event_ids(&self, workpack_id: WorkpackId) -> PortResult<BTreeSet<EventId>> {
        Ok(self.events(workpack_id)?.iter().map(|e| e.meta.event_id).collect())
    }

    /// The events of one body type, by [`kotev_domain::event::EventBody::type_name`].
    fn events_of_type(&self, workpack_id: WorkpackId, type_name: &str) -> PortResult<Vec<RecordedEvent>> {
        Ok(self.events(workpack_id)?.into_iter().filter(|e| e.payload.body.type_name() == type_name).collect())
    }

    /// The events one device wrote.
    fn events_of_device(&self, workpack_id: WorkpackId, device_id: DeviceId) -> PortResult<Vec<RecordedEvent>> {
        Ok(self.events(workpack_id)?.into_iter().filter(|e| e.meta.device_id == device_id).collect())
    }

    /// The events that name `own_prev` as their device's previous event.
    fn next_own_events(&self, workpack_id: WorkpackId, own_prev: EventId) -> PortResult<Vec<RecordedEvent>> {
        Ok(self.events(workpack_id)?.into_iter().filter(|e| e.payload.own_prev == Some(own_prev)).collect())
    }

    /// The events this PC first held at or after `since`, each with that time.
    fn held_since(&self, workpack_id: WorkpackId, since: UtcMillis) -> PortResult<Vec<(RecordedEvent, UtcMillis)>> {
        let held = self.first_held(workpack_id)?;
        Ok(self
            .events(workpack_id)?
            .into_iter()
            .filter_map(|e| held.get(&e.meta.event_id).copied().filter(|at| *at >= since).map(|at| (e, at)))
            .collect())
    }

    /// The tombstone, if this PC has purged the Work Pack. A purged Work Pack takes no event,
    /// key or file again.
    fn shredded(&self, workpack_id: WorkpackId) -> PortResult<Option<Tombstone>>;
    /// Events written here and not yet confirmed uploaded, oldest first.
    fn outbox(&self, limit: usize) -> PortResult<Vec<RecordedEvent>>;
    /// Marks an event uploaded. Marking it twice is not an error.
    fn mark_uploaded(&self, event_id: EventId) -> PortResult<()>;
}

/// This PC's copies of section versions: the sealed bytes as they travel through the Work
/// Pack, and the draft they decrypt to. The draft is tender content, so an implementation
/// keeps both inside the encrypted store, where shredding the tender deletes them.
pub trait SectionFiles: Send + Sync {
    /// The stored bytes `seal_object` returned for a version written on this PC.
    fn sealed(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<Option<Vec<u8>>>;
    /// Whether this PC already holds the version in this Work Pack.
    fn holds(&self, workpack_id: WorkpackId, version_id: VersionId) -> PortResult<bool>;
    /// Keeps a version of a Work Pack: the stored bytes, already checked against their name,
    /// and the draft they decrypt to. Keeping the same version again changes nothing.
    fn keep(&self, workpack_id: WorkpackId, version_id: VersionId, sealed: &[u8], draft: &[u8]) -> PortResult<()>;
}

/// The sealed envelope of every event this PC holds, as it travels. A PC that finds an event
/// missing from the Work Pack puts back the author's own bytes, which no other PC could make.
/// They are ciphertext under the tender's key, kept inside the encrypted store, and a purge
/// deletes them with the events.
pub trait Envelopes: Send + Sync {
    fn envelope(&self, workpack_id: WorkpackId, event_id: EventId) -> PortResult<Option<Vec<u8>>>;
    /// Keeps an envelope that opened under its name. Keeping one again changes nothing, and a
    /// Work Pack this PC shredded keeps nothing.
    fn keep_envelope(&self, workpack_id: WorkpackId, event_id: EventId, bytes: &[u8]) -> PortResult<()>;
    /// Remembers that the recovery kit attested an event that the store does not hold, and whether this PC `opened` it.
    /// The next kit signs the list of them (ADR-0091).
    fn note_attested(&self, event_id: EventId, opened: bool) -> PortResult<()>;
}

/// This PC's own history as the Work Pack showed it, kept where a restore of the data folder
/// does not reach: the operating system's key store. A store restored from a backup can lack
/// the PC's later events, and writing on top of it would fork the PC's own history.
pub trait OwnHistory: Send + Sync {
    /// The last of this PC's own events a listing of the Work Pack showed.
    fn last_listed(&self, workpack_id: WorkpackId) -> PortResult<Option<EventId>>;
    /// Replaces the record. `None` forgets it, after the key holder chose to go on without it.
    fn record_listed(&self, workpack_id: WorkpackId, event_id: Option<EventId>) -> PortResult<()>;
    /// Whether this PC has pulled the Work Pack since the app started.
    fn pulled_since_start(&self, workpack_id: WorkpackId) -> PortResult<bool>;
    fn mark_pulled(&self, workpack_id: WorkpackId) -> PortResult<()>;
}

/// The hash-chained audit log on this PC (C-14).
pub trait AuditLog: Send + Sync {
    fn append(&self, entry: AuditEntry) -> PortResult<AuditRecord>;
    fn records(&self) -> PortResult<Vec<AuditRecord>>;
}

/// The Compliance Rail: scores a tender from its state alone (FR-40, FR-41).
pub trait ReadinessCalculator: Send + Sync {
    fn compute(&self, state: &TenderState, at: UtcMillis) -> TenderReadiness;
}

/// Settings that never leave this PC or the organisation.
pub trait LocalPolicy: Send + Sync {
    fn org_policy(&self) -> PortResult<OrgPolicy>;
    /// Whether the owner has marked this section publishable. Private work stays on the PC (FR-86).
    fn section_publishable(&self, section_id: SectionId) -> PortResult<bool>;
}

/// What a Work Pack object is, read back from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    /// One signed, encrypted event.
    Event(EventId),
    /// The encrypted draft of one section version.
    SectionVersion(VersionId),
    /// A content key sealed to one device. It travels beside the event stream, because a
    /// device cannot decrypt any event of an epoch before it holds that epoch's key.
    KeyGrant { epoch: u32, device_id: DeviceId },
    /// A content key sealed to the organisation's recovery key, so the recovery kit can
    /// restore access when the Authority's PC is lost (UC-13).
    RecoveryGrant { epoch: u32 },
    /// One serial of the Authority's signed device directory. It travels with the Work Pack,
    /// so a PC learns of a new or removed PC on its next pull.
    Directory { serial: u64 },
    /// A Bid Manager's signed, double-sealed list of offered passages for this Work Pack.
    Offers { device_id: DeviceId, written_at: u64 },
    /// One device's signed, sealed alert address record carried via a live Work Pack.
    AlertAddress { device_id: DeviceId, saved_at: u64 },
    /// The Authority's signed standby sender designation carried via a live Work Pack.
    StandbyPc { updated_at: u64 },
    /// The Authority's signed, sealed delivery credentials and addresses for the standby PC.
    StandbyDelivery { device_id: DeviceId, updated_at: u64 },
    /// A sender's signed, tender-sealed log of external reminder attempts for this Work Pack.
    ReminderAttempts { device_id: DeviceId, updated_at: u64 },
    /// An Authority PC's signed, double-sealed decision trail handed to its successor.
    DecisionTrail { device_id: DeviceId, written_at: u64 },
}

/// A name inside a Work Pack folder or bucket. Built only from identifiers, never from user text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectName(String);

impl ObjectName {
    pub fn of(kind: ObjectKind) -> Self {
        Self(match kind {
            ObjectKind::Event(event_id) => format!("events/{event_id}.json"),
            ObjectKind::SectionVersion(version_id) => format!("objects/{version_id}.bin"),
            ObjectKind::KeyGrant { epoch, device_id } => format!("keys/{epoch}-{device_id}.json"),
            ObjectKind::RecoveryGrant { epoch } => format!("keys/{epoch}-recovery.json"),
            ObjectKind::Directory { serial } => format!("directory/{serial}.json"),
            ObjectKind::Offers { device_id, written_at } => format!("offers/{device_id}-{written_at}.json"),
            ObjectKind::AlertAddress { device_id, saved_at } => format!("alerts/{device_id}-{saved_at}.json"),
            ObjectKind::StandbyPc { updated_at } => format!("standby/pc-{updated_at}.json"),
            ObjectKind::StandbyDelivery { device_id, updated_at } => {
                format!("standby/delivery-{device_id}-{updated_at}.json")
            }
            ObjectKind::ReminderAttempts { device_id, updated_at } => {
                format!("attempts/{device_id}-{updated_at}.json")
            }
            ObjectKind::DecisionTrail { device_id, written_at } => {
                format!("decisions/{device_id}-{written_at}.json")
            }
        })
    }

    pub fn event(event_id: EventId) -> Self {
        Self::of(ObjectKind::Event(event_id))
    }

    pub fn section_version(version_id: VersionId) -> Self {
        Self::of(ObjectKind::SectionVersion(version_id))
    }

    pub fn key_grant(epoch: u32, device_id: DeviceId) -> Self {
        Self::of(ObjectKind::KeyGrant { epoch, device_id })
    }

    pub fn recovery_grant(epoch: u32) -> Self {
        Self::of(ObjectKind::RecoveryGrant { epoch })
    }

    pub fn directory(serial: u64) -> Self {
        Self::of(ObjectKind::Directory { serial })
    }

    pub fn offers(device_id: DeviceId, written_at: u64) -> Self {
        Self::of(ObjectKind::Offers { device_id, written_at })
    }

    pub fn alert_address(device_id: DeviceId, saved_at: u64) -> Self {
        Self::of(ObjectKind::AlertAddress { device_id, saved_at })
    }

    pub fn standby_pc(updated_at: u64) -> Self {
        Self::of(ObjectKind::StandbyPc { updated_at })
    }

    pub fn standby_delivery(device_id: DeviceId, updated_at: u64) -> Self {
        Self::of(ObjectKind::StandbyDelivery { device_id, updated_at })
    }

    pub fn reminder_attempts(device_id: DeviceId, updated_at: u64) -> Self {
        Self::of(ObjectKind::ReminderAttempts { device_id, updated_at })
    }

    pub fn decision_trail(device_id: DeviceId, written_at: u64) -> Self {
        Self::of(ObjectKind::DecisionTrail { device_id, written_at })
    }

    /// Accepts a listed name only if it is exactly what `of` writes for some kind.
    /// Anything else in the folder is not ours and is ignored.
    pub fn parse(name: &str) -> Option<Self> {
        let kind = Self::read_kind(name)?;
        // Rebuilding and comparing admits one spelling per object: no leading zeros, no case variants.
        Some(Self::of(kind)).filter(|canonical| canonical.0 == name)
    }

    fn read_kind(name: &str) -> Option<ObjectKind> {
        let id = |stem: &str| stem.parse::<Uuid7>().ok();
        let device_and_time = |stem: &str| {
            let (device, time) = stem.rsplit_once('-')?;
            Some((id(device)?.into(), time.parse().ok()?))
        };
        if let Some(stem) = name.strip_prefix("events/").and_then(|rest| rest.strip_suffix(".json")) {
            return Some(ObjectKind::Event(stem.parse().ok()?));
        }
        if let Some(stem) = name.strip_prefix("objects/").and_then(|rest| rest.strip_suffix(".bin")) {
            return Some(ObjectKind::SectionVersion(stem.parse().ok()?));
        }
        if let Some(stem) = name.strip_prefix("directory/").and_then(|rest| rest.strip_suffix(".json")) {
            return Some(ObjectKind::Directory { serial: stem.parse().ok()? });
        }
        if let Some(stem) = name.strip_prefix("offers/").and_then(|rest| rest.strip_suffix(".json")) {
            let (device_id, written_at) = device_and_time(stem)?;
            return Some(ObjectKind::Offers { device_id, written_at });
        }
        if let Some(stem) = name.strip_prefix("alerts/").and_then(|rest| rest.strip_suffix(".json")) {
            let (device_id, saved_at) = device_and_time(stem)?;
            return Some(ObjectKind::AlertAddress { device_id, saved_at });
        }
        if let Some(stem) = name.strip_prefix("standby/pc-").and_then(|rest| rest.strip_suffix(".json")) {
            return Some(ObjectKind::StandbyPc { updated_at: stem.parse().ok()? });
        }
        if let Some(stem) = name.strip_prefix("standby/delivery-").and_then(|rest| rest.strip_suffix(".json")) {
            let (device_id, updated_at) = device_and_time(stem)?;
            return Some(ObjectKind::StandbyDelivery { device_id, updated_at });
        }
        if let Some(stem) = name.strip_prefix("attempts/").and_then(|rest| rest.strip_suffix(".json")) {
            let (device_id, updated_at) = device_and_time(stem)?;
            return Some(ObjectKind::ReminderAttempts { device_id, updated_at });
        }
        if let Some(stem) = name.strip_prefix("decisions/").and_then(|rest| rest.strip_suffix(".json")) {
            let (device_id, written_at) = device_and_time(stem)?;
            return Some(ObjectKind::DecisionTrail { device_id, written_at });
        }
        let (epoch, recipient) =
            name.strip_prefix("keys/").and_then(|rest| rest.strip_suffix(".json"))?.split_once('-')?;
        let epoch = epoch.parse().ok()?;
        Some(if recipient == "recovery" {
            ObjectKind::RecoveryGrant { epoch }
        } else {
            ObjectKind::KeyGrant { epoch, device_id: id(recipient)?.into() }
        })
    }

    /// What this object is. `None` cannot happen for a name built here; it is an `Option`
    /// so that no caller needs a panic path.
    pub fn kind(&self) -> Option<ObjectKind> {
        Self::read_kind(&self.0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// [`Transport::set_aside`] where a Work Pack has no way to do it.
pub const CANNOT_SET_ASIDE: PortError =
    PortError::new(PortErrorKind::Denied, "this work pack cannot set an object aside");

/// Where a Work Pack's ciphertext lives: a shared folder in Phase 2, a hosted API in Phase 3.
/// Objects are immutable. `put` of an existing name with the same bytes succeeds and with
/// different bytes fails, so a sync tool can never merge or overwrite a version.
pub trait Transport: Send + Sync {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()>;
    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>>;
    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>>;

    /// Takes `name` out of the listing when it still holds exactly `seen`: bytes that are not
    /// what any author stored under that name, as someone who can write to the Work Pack left
    /// them. The name is then missing, and a PC that holds the right bytes puts them back.
    /// Taking it out again, or a name already gone, succeeds.
    fn set_aside(&self, _workpack_id: WorkpackId, _name: &ObjectName, _seen: &[u8]) -> PortResult<()> {
        Err(CANNOT_SET_ASIDE)
    }

    /// Takes `name` out as [`Transport::set_aside`] does and keeps no copy, for an object that somebody who should
    /// not can still open. A folder cannot compare and delete in one step, so only one PC at a time may call it for a
    /// name that somebody still fills. No default: a wrapper that forgot it would keep a copy without saying so.
    fn destroy(&self, workpack_id: WorkpackId, name: &ObjectName, seen: &[u8]) -> PortResult<()>;
}

/// How a page was routed before text extraction or OCR.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PageKind {
    #[default]
    Native,
    Scan,
    GarbledText,
    Image,
}

impl PageKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Scan => "scan",
            Self::GarbledText => "garbled_text",
            Self::Image => "image",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "native" => Some(Self::Native),
            "scan" => Some(Self::Scan),
            "garbled_text" => Some(Self::GarbledText),
            "image" => Some(Self::Image),
            _ => None,
        }
    }
}

/// Layout element kind for a character range within a parsed page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Title,
    Heading,
    Paragraph,
    ListItem,
    Table,
}

impl BlockKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Heading => "heading",
            Self::Paragraph => "paragraph",
            Self::ListItem => "list_item",
            Self::Table => "table",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "title" => Some(Self::Title),
            "heading" => Some(Self::Heading),
            "paragraph" => Some(Self::Paragraph),
            "list_item" => Some(Self::ListItem),
            "table" => Some(Self::Table),
            _ => None,
        }
    }
}

/// Normalized top-left page rectangle stored in basis points (`0..=10_000` for `[0.0, 1.0]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NormalizedBbox {
    x0: u16,
    y0: u16,
    x1: u16,
    y1: u16,
}

impl NormalizedBbox {
    pub const MAX: u16 = 10_000;

    pub const fn new(x0: u16, y0: u16, x1: u16, y1: u16) -> Option<Self> {
        if x0 < x1 && x1 <= Self::MAX && y0 < y1 && y1 <= Self::MAX { Some(Self { x0, y0, x1, y1 }) } else { None }
    }

    pub const fn x0(self) -> u16 {
        self.x0
    }

    pub const fn y0(self) -> u16 {
        self.y0
    }

    pub const fn x1(self) -> u16 {
        self.x1
    }

    pub const fn y1(self) -> u16 {
        self.y1
    }

    pub fn to_unit_f64(self) -> [f64; 4] {
        let max = f64::from(Self::MAX);
        [f64::from(self.x0) / max, f64::from(self.y0) / max, f64::from(self.x1) / max, f64::from(self.y1) / max]
    }
}

/// Provenance span linking a Unicode character range on a page to its source box and OCR score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageBlock {
    pub kind: BlockKind,
    pub char_start: u32,
    pub char_end: u32,
    pub bbox: Option<NormalizedBbox>,
    pub confidence: Option<u8>,
}

/// Document-level parser/OCR provenance reported by the worker (zero paths or document text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrProvenance {
    pub engine: String,
    pub model_manifest_sha256: Option<Sha256Hex>,
    pub languages: Vec<String>,
    pub pages_ocr: u32,
    pub mean_confidence: Option<u8>,
    pub min_confidence: Option<u8>,
}

/// One page of a parsed document. The text comes from the file or from OCR, never from a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPage {
    pub number: PageNo,
    pub text: String,
    /// The headings above this page's content, outermost first.
    pub heading_path: Vec<String>,
    pub ocr_used: bool,
    pub ocr_confidence: Option<u8>,
    pub page_kind: PageKind,
    pub blocks: Vec<PageBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDocument {
    pub sha256: Sha256Hex,
    pub pages: Vec<ParsedPage>,
    /// The words of the page headers and footers, each line once. They say whose document it is (FR-106), and
    /// no page holds them.
    pub margins: String,
    pub ocr_provenance: Option<OcrProvenance>,
}

/// The Python parsing worker, reached over stdio. Files are untrusted input.
pub trait DocumentParser: Send + Sync {
    /// The pre-flight check: is the file scanned, unreadable or password-protected (FR-80)?
    fn preflight(&self, file: &std::path::Path) -> PortResult<ReadabilityReport>;
    fn parse(&self, file: &std::path::Path) -> PortResult<ParsedDocument>;
}

/// A request for model output held to a JSON schema by grammar constraints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationRequest {
    pub system: String,
    /// Untrusted document text goes here, never into `system`.
    pub user: String,
    /// The JSON Schema the output must match.
    pub json_schema: String,
    pub max_tokens: u32,
}

/// Mode A: the local model. Its output is data to check, never a decision.
pub trait TextGenerator: Send + Sync {
    fn generate_json(&self, request: &GenerationRequest) -> PortResult<String>;
}

/// One row of the external send log. It holds the excerpt's SHA-256, never the excerpt (C-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSendRecord {
    pub send_id: Uuid7,
    pub tender_id: WorkpackId,
    pub provider: String,
    pub excerpt_hash: Sha256Hex,
    /// How many spans redaction replaced before the send.
    pub redactions: u32,
    pub confirmed_by: KeyId,
    pub sent_at: UtcMillis,
}

/// The external send log on this PC (C-13). The Mode B client appends a send's row before the
/// request leaves, and sends nothing when the append fails.
pub trait ExternalSendLog: Send + Sync {
    fn append(&self, record: ExternalSendRecord) -> PortResult<()>;
}

pub trait Embedder: Send + Sync {
    fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>>;
}

/// One search hit from the local index. The rank is 1 for the best match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexHit {
    pub chunk_rowid: i64,
    pub rank: u32,
}

/// The keyword and vector indexes over this PC's own files. Never synced.
pub trait ChunkIndex: Send + Sync {
    fn keyword_search(&self, query: &str, limit: u32) -> PortResult<Vec<IndexHit>>;
    fn vector_search(&self, embedding: &[f32], limit: u32) -> PortResult<Vec<IndexHit>>;
}

/// One way out of the app for an alert: email, phone push, SMS.
/// The signature takes an `ExternalPayload`, so a route cannot be given more than C-12 allows.
pub trait NotificationRoute: Send + Sync {
    fn channel(&self) -> Channel;
    /// Sends one alert and returns the provider's reference for the reminder log.
    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11";
    const NAME: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

    #[test]
    fn c_19_an_object_name_is_built_only_from_identifiers() {
        let id: Uuid7 = ID.parse().unwrap();
        let kinds = [
            (ObjectKind::Event(NAME.parse().unwrap()), format!("events/{NAME}.json")),
            (ObjectKind::SectionVersion(NAME.parse().unwrap()), format!("objects/{NAME}.bin")),
            (ObjectKind::KeyGrant { epoch: 3, device_id: id.into() }, format!("keys/3-{ID}.json")),
            (ObjectKind::RecoveryGrant { epoch: 3 }, "keys/3-recovery.json".to_owned()),
            (ObjectKind::Directory { serial: 7 }, "directory/7.json".to_owned()),
            (ObjectKind::Directory { serial: u64::MAX }, "directory/18446744073709551615.json".to_owned()),
            (ObjectKind::Offers { device_id: id.into(), written_at: 42 }, format!("offers/{ID}-42.json")),
            (ObjectKind::AlertAddress { device_id: id.into(), saved_at: 43 }, format!("alerts/{ID}-43.json")),
            (ObjectKind::StandbyPc { updated_at: 44 }, "standby/pc-44.json".to_owned()),
            (
                ObjectKind::StandbyDelivery { device_id: id.into(), updated_at: 45 },
                format!("standby/delivery-{ID}-45.json"),
            ),
            (ObjectKind::ReminderAttempts { device_id: id.into(), updated_at: 46 }, format!("attempts/{ID}-46.json")),
            (ObjectKind::DecisionTrail { device_id: id.into(), written_at: 47 }, format!("decisions/{ID}-47.json")),
        ];
        for (kind, text) in kinds {
            let name = ObjectName::of(kind);
            assert_eq!(name.as_str(), text);
            assert_eq!(ObjectName::parse(&text), Some(name.clone()));
            assert_eq!(name.kind(), Some(kind));
        }
    }

    #[test]
    fn a_listed_name_with_any_other_shape_is_ignored() {
        let hostile = [
            "events/../../secrets.json".to_owned(),
            format!("events/{NAME}.json.tmp"),
            "events/not-a-uuid.json".to_owned(),
            format!("events/{ID}.json"),
            format!("objects/{ID}.bin"),
            format!("objects/{NAME}.json"),
            format!("events/{}.json", NAME.to_uppercase()),
            format!("events/{}.json", &NAME[1..]),
            format!("keys/03-{ID}.json"),
            format!("keys/+3-{ID}.json"),
            format!("keys/-3-{ID}.json"),
            format!("keys/4294967296-{ID}.json"),
            "keys/3-Recovery.json".to_owned(),
            "keys/recovery.json".to_owned(),
            format!("keys/3-{ID}.bin"),
            format!("keys/3/{ID}.json"),
            "directory/07.json".to_owned(),
            "directory/+7.json".to_owned(),
            "directory/-7.json".to_owned(),
            "directory/18446744073709551616.json".to_owned(),
            "directory/7.bin".to_owned(),
            "directory/latest.json".to_owned(),
            "directory/.json".to_owned(),
            format!("directory/{ID}.json"),
            "directories/7.json".to_owned(),
            format!("offers/{ID}-042.json"),
            format!("offers/{ID}--42.json"),
            format!("offers/{}-42.json", ID.to_uppercase()),
            format!("alerts/{ID}-01.json"),
            "alerts/not-a-uuid-1.json".to_owned(),
            "standby/pc-01.json".to_owned(),
            "standby/pc--1.json".to_owned(),
            format!("standby/delivery-{ID}-01.json"),
            format!("standby/delivery-{ID}.json"),
            format!("attempts/{ID}-01.json"),
            "attempts/123.json".to_owned(),
            format!("decisions/{ID}-01.json"),
            format!("decisions/{}-47.json", ID.to_uppercase()),
            "decisions/123.json".to_owned(),
            "desktop.ini".to_owned(),
            String::new(),
        ];
        for name in hostile {
            assert_eq!(ObjectName::parse(&name), None, "{name}");
        }
    }

    #[test]
    fn a_port_error_shows_only_its_kind_and_fixed_context() {
        let err = PortError::new(PortErrorKind::Corrupt, "envelope signature");
        assert_eq!(err.to_string(), "corrupt: envelope signature");
    }
}
