//! Ports: everything the application needs from the outside world, as traits.
//!
//! Adapters implement these at the edge. Ports are synchronous on purpose: a command runs
//! inside one `SQLite` transaction on one writer, and the shell moves slow calls onto a
//! blocking thread. That keeps every use case testable without an async runtime.

use std::fmt;

use kotev_domain::audit::{AuditEntry, AuditRecord};
use kotev_domain::event::RecordedEvent;
use kotev_domain::ids::{EventId, SectionId, Uuid7, WorkpackId};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::org::Roster;
use kotev_domain::policy::{OrgPolicy, SendPermit};
use kotev_domain::readiness::{BandThresholds, TenderReadiness};
use kotev_domain::state::{Fold, TenderState};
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
}

pub trait Digest: Send + Sync {
    fn sha256(&self, bytes: &[u8]) -> Sha256Hex;
}

/// Everything one command writes, applied in a single transaction or not at all.
#[derive(Debug, Clone, Copy)]
pub struct Commit<'a> {
    pub workpack_id: WorkpackId,
    /// Events to append. The store skips any `event_id` it already holds.
    pub new_events: &'a [RecordedEvent],
    /// True for events written on this PC: each also gets an outbox row for upload.
    pub upload: bool,
    /// The fold after these events. The store rewrites the tender's read models from it.
    pub fold: &'a Fold,
    pub readiness: &'a TenderReadiness,
    pub audit: &'a [AuditEntry],
}

/// The local event store, its outbox and the read models, in one encrypted file.
pub trait WorkPackStore: Send + Sync {
    /// Every event held for a Work Pack, in any order.
    fn events(&self, workpack_id: WorkpackId) -> PortResult<Vec<RecordedEvent>>;
    fn commit(&self, commit: Commit<'_>) -> PortResult<()>;
    /// Events written here and not yet confirmed uploaded, oldest first.
    fn outbox(&self, limit: usize) -> PortResult<Vec<RecordedEvent>>;
    /// Marks an event uploaded. Marking it twice is not an error.
    fn mark_uploaded(&self, event_id: EventId) -> PortResult<()>;
}

/// The hash-chained audit log on this PC (C-14).
pub trait AuditLog: Send + Sync {
    fn append(&self, entry: AuditEntry) -> PortResult<AuditRecord>;
    fn records(&self) -> PortResult<Vec<AuditRecord>>;
}

/// The Compliance Rail: scores a tender from its state alone (FR-40, FR-41).
pub trait ReadinessCalculator: Send + Sync {
    fn compute(&self, state: &TenderState, bands: BandThresholds, at: UtcMillis) -> TenderReadiness;
}

/// Who may write to a Work Pack. The licensing adapter keeps this from the organisation's key ring.
pub trait RosterSource: Send + Sync {
    fn roster(&self, workpack_id: WorkpackId) -> PortResult<Roster>;
}

/// Settings that never leave this PC or the organisation.
pub trait LocalPolicy: Send + Sync {
    fn org_policy(&self) -> PortResult<OrgPolicy>;
    /// Whether the owner has marked this section publishable. Private work stays on the PC (FR-86).
    fn section_publishable(&self, section_id: SectionId) -> PortResult<bool>;
}

/// A name inside a Work Pack folder or bucket. Built only from identifiers, never from user text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectName(String);

impl ObjectName {
    pub fn event(event_id: EventId) -> Self {
        Self(format!("events/{event_id}.json"))
    }

    pub fn section_version(version_id: kotev_domain::ids::VersionId) -> Self {
        Self(format!("objects/{version_id}.bin"))
    }

    /// Accepts a listed name only if it has one of the two shapes above.
    pub fn parse(name: &str) -> Option<Self> {
        let (stem, is_event) = match (name.strip_prefix("events/"), name.strip_prefix("objects/")) {
            (Some(rest), _) => (rest.strip_suffix(".json")?, true),
            (_, Some(rest)) => (rest.strip_suffix(".bin")?, false),
            _ => return None,
        };
        let id: Uuid7 = stem.parse().ok()?;
        Some(if is_event { Self::event(id.into()) } else { Self::section_version(id.into()) })
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where a Work Pack's ciphertext lives: a shared folder in Phase 2, a hosted API in Phase 3.
/// Objects are immutable. `put` of an existing name with the same bytes succeeds and with
/// different bytes fails, so a sync tool can never merge or overwrite a version.
pub trait Transport: Send + Sync {
    fn put(&self, workpack_id: WorkpackId, name: &ObjectName, bytes: &[u8]) -> PortResult<()>;
    fn list(&self, workpack_id: WorkpackId) -> PortResult<Vec<ObjectName>>;
    fn get(&self, workpack_id: WorkpackId, name: &ObjectName) -> PortResult<Vec<u8>>;
}

/// One page of a parsed document. The text comes from the file or from OCR, never from a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPage {
    pub number: PageNo,
    pub text: String,
    /// The headings above this page's content, outermost first.
    pub heading_path: Vec<String>,
    pub ocr_used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDocument {
    pub sha256: Sha256Hex,
    pub pages: Vec<ParsedPage>,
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

/// Mode B: a cloud model. It cannot be called without a `SendPermit` (C-13).
pub trait CloudGenerator: Send + Sync {
    fn generate_json(&self, permit: &SendPermit, request: &GenerationRequest) -> PortResult<String>;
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

    #[test]
    fn c_19_an_object_name_is_built_only_from_an_identifier() {
        let id: Uuid7 = "0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11".parse().unwrap();
        let name = ObjectName::event(id.into());
        assert_eq!(name.as_str(), "events/0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11.json");
        assert_eq!(ObjectName::parse(name.as_str()), Some(name));
        assert_eq!(
            ObjectName::parse("objects/0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11.bin").map(|n| n.as_str().to_owned()),
            Some("objects/0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11.bin".to_owned())
        );
    }

    #[test]
    fn a_listed_name_with_any_other_shape_is_ignored() {
        for hostile in [
            "events/../../secrets.json",
            "events/0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11.json.tmp",
            "events/not-a-uuid.json",
            "objects/0193c5e2-7b1a-7c3e-9a1f-4b2d6e8f0a11.json",
            "desktop.ini",
            "",
        ] {
            assert_eq!(ObjectName::parse(hostile), None, "{hostile}");
        }
    }

    #[test]
    fn a_port_error_shows_only_its_kind_and_fixed_context() {
        let err = PortError::new(PortErrorKind::Corrupt, "envelope signature");
        assert_eq!(err.to_string(), "corrupt: envelope signature");
    }
}
