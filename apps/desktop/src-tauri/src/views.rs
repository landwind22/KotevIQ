//! The commands the interface calls, as plain functions over the folded tender state.
//!
//! Each reply matches `apps/desktop/src/bindings/schema.ts` field for field; the committed
//! fixtures prove it from both sides. The interface never scores: readiness arrives as basis
//! points with the band and the rule beside it. No reply carries a path.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;
use std::time::Duration;

use base64::Engine as _;
use kotev_ai::{MANIFEST, ModelRole, Pin, Tier};
use kotev_app::ports::{
    AuditLog as _, Embedder, LocalPolicy as _, NormalizedBbox, ReadinessCalculator as _, WorkPackStore as _,
};
use kotev_crypto::directory::{DeviceStatus, DirectoryEntry};
use kotev_deadline::plan::{Reminder, deadline_reminder_times};
use kotev_domain::event::{ApprovalReleased, EventBody, ImportedForPolish, MissingItemOpened, MissingItemResolved};
use kotev_domain::ids::{DocId, KeyId, MilestoneId, ReqId, SectionId, SuggestionId, Uuid7, WorkpackId};
use kotev_domain::notification::NotificationStatus;
use kotev_domain::org::{Department, KeyHolder, KeyStatus, Role};
use kotev_domain::readiness::{
    Band, ItemCounts, READINESS_MODEL, ReleaseRule, ScoreChange, ScoreLine, TenderReadiness,
};
use kotev_domain::state::TenderState;
use kotev_domain::suggestion::{Origin, SuggestionSource};
use kotev_domain::tender::{
    Channel, DocKind, Doubt, EvidenceForm, MissingItem, NonEmptyText, PageNo, ReadabilityReport, Requirement,
    RequirementStatus, Section, Sha256Hex, Tender, TenderDocument, TenderStatus,
};
use kotev_domain::time::{Deadline, PlainDate, TzName, UtcMillis};
use kotev_heritage::{Ownership, PrivacyFlag, RRF_K};
use kotev_readiness::quality::Recurring;
use kotev_readiness::{
    BidAdvisory, ExpiringEvidenceAlert, HistoricalOutcomeSample, Rail, ReadinessForecast, SnapshotSample, bid_advisory,
    expiring_evidence, forecast_readiness,
};
use kotev_store::{
    InAppAlert, StepKind, StoredSuggestion, SuggestionDecision, SuggestionStep, TenderOutcome, TenderReadinessPoint,
};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

use crate::analytics::{
    AiModelTelemetryView, AutomationHygieneView, DeptRoiRollupView, OperationalAnalyticsView, TelemetryEmbedder,
};
use crate::app::{App, SyncReport};
use crate::bid_pack::BidPackView;
use crate::bid_rules::{BidRulesView, not_in_tender};
use crate::blind_test::{BlindScoreView, BlindTestView};
use crate::change_trace::{LeadInputView, can_carry};
use crate::error::{CommandError, ErrorCode};
use crate::library::LibraryPassageView;
use crate::offers::passage_hash;
use crate::operations::InAppAlertView;
use crate::organisation_names::{FileOwnership, ownership_code};
use crate::owners::{belongs_to, owned_section, owned_sections, visible_requirements};
use crate::passages::Passages;
use crate::polish_drafts::{KnownTenders, require_before_release};
use crate::release_review::{
    OwnReleaseView, ReleaseReviewsView, own_release, release_reviews, review_alert_key, reviews_due,
};
use crate::reuse::{Judged, Warnings, judge};

/// Who is signed in on this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionView {
    pub key_id: KeyId,
    pub person: NonEmptyText,
    pub role: Role,
    pub department: Option<Department>,
    pub time_zone: TzName,
    pub current_tender_id: Option<WorkpackId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncStatusView {
    pub last_synced_at: Option<UtcMillis>,
    /// Whether the Work Pack folder can be reached now.
    pub online: bool,
    /// What the window's last pass of sync and reminders found, until its next pass; `None`
    /// before the first (ADR-0049).
    pub last_pass: Option<PassView>,
    /// The changes of this PC that have not reached the Work Pack.
    pub unsent: u32,
}

/// How the sync of a pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncEnd {
    Finished,
    /// It stopped, or a tender could not be read. [`PassView::failure`] has the reason.
    Stopped,
    /// The Work Pack, or a part of it, was out of reach.
    OutOfReach,
}

/// What one pass of the window found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PassView {
    pub at: UtcMillis,
    pub sync_end: SyncEnd,
    /// [`SyncReport::raises_n_17`].
    pub n_17: bool,
    /// [`SyncReport::left_something_out`].
    pub left_out: bool,
    /// [`SyncReport::raises_n_19`].
    pub n_19: bool,
    /// How many [`SyncReport::succession_unchecked`] names.
    pub succession_unchecked: usize,
    /// Why the sync did not finish. `None` when the place was only out of reach during the round.
    pub failure: Option<CommandError>,
    /// Why the check of the reminders and of the due deletions did not finish.
    pub reminders_failure: Option<CommandError>,
    /// Object names this pass refused for good. Empty when N-17 rose for another reason.
    pub n_17_objects: Vec<String>,
    /// How many [`SyncReport::from_a_newer_app`] names.
    pub from_a_newer_app: usize,
}

impl PassView {
    /// What a pass that started `at` found in its sync and its due check. Of the sync, its own failure is
    /// named first, then the first Work Pack whose pull failed, then why the upload stopped, then a refusal for
    /// this PC's clock in the middle of a pull. A place that is out of reach is told apart from a failure.
    pub(crate) fn of<T>(
        at: UtcMillis,
        synced: &Result<SyncReport, CommandError>,
        delivered: &Result<T, CommandError>,
    ) -> Self {
        let found = synced.as_ref().ok();
        let pull_failed = found.and_then(|report| report.failed.values().next()).cloned().map(CommandError::from);
        let push_stopped = found.and_then(|report| report.pushed.stopped).map(CommandError::from);
        let is_outage = |error: &CommandError| error.code == ErrorCode::Unavailable;
        let push_failed = push_stopped.filter(|stopped| !is_outage(stopped));
        let waits_for = || found.into_iter().flat_map(SyncReport::waits_for).map(CommandError::from);
        let cut_short = waits_for().find(|error| error.code == ErrorCode::ClockOff);
        let stopped = synced.as_ref().err().copied().or(pull_failed).or(push_failed).or(cut_short);
        let is_out_of_reach = stopped.as_ref().map_or_else(
            || {
                found.is_some_and(|report| report.offline)
                    || push_stopped.as_ref().is_some_and(is_outage)
                    || waits_for().any(|error| is_outage(&error))
            },
            is_outage,
        );
        Self {
            at,
            sync_end: match stopped {
                _ if is_out_of_reach => SyncEnd::OutOfReach,
                Some(_) => SyncEnd::Stopped,
                None => SyncEnd::Finished,
            },
            n_17: found.is_some_and(SyncReport::raises_n_17),
            left_out: found.is_some_and(SyncReport::left_something_out),
            n_19: found.is_some_and(SyncReport::raises_n_19),
            succession_unchecked: found.map_or(0, |report| report.succession_unchecked().len()),
            failure: stopped,
            reminders_failure: delivered.as_ref().err().copied(),
            n_17_objects: found.map_or_else(Vec::new, |report| {
                report.refused_for_good().into_iter().map(|name| name.as_str().to_owned()).collect()
            }),
            from_a_newer_app: found.map_or(0, |report| report.from_a_newer_app().len()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionReadinessView {
    pub section_id: SectionId,
    pub basis_points: Option<u16>,
    pub others_basis_points: Option<u16>,
    pub band: Option<Band>,
    pub gate_open: u32,
    pub counts: ItemCounts,
    pub lines: Vec<ScoreLine>,
}

/// The Compliance Rail's result as the interface shows it. The raw tally can exceed what a
/// JavaScript number holds exactly, so it stays here and only basis points cross.
#[expect(clippy::struct_excessive_bools, reason = "independent facts that the screen shows one by one")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadinessView {
    pub basis_points: Option<u16>,
    /// The score without the mandatory gates. None when nothing else counts.
    pub others_basis_points: Option<u16>,
    pub band: Option<Band>,
    pub blocked: bool,
    pub open_doubts: u32,
    /// Critical requirements that stand at zero. One is enough to hold the bid (ADR-0082).
    pub open_critical: u32,
    /// Whether the bid may be released.
    pub ready: bool,
    /// A good bid that may not be released yet: it lacks nothing but the last points of its score.
    pub good: bool,
    /// The score is so near the least one that a single judgement decides.
    pub close_call: bool,
    pub counts: ItemCounts,
    pub sections: Vec<SectionReadinessView>,
    pub computed_at: UtcMillis,
    pub rule: ReleaseRule,
}

impl ReadinessView {
    fn of(readiness: &TenderReadiness, rule: ReleaseRule) -> Self {
        Self {
            basis_points: readiness.score.all.basis_points(),
            others_basis_points: readiness.score.others.basis_points(),
            band: readiness.band,
            blocked: readiness.blocked,
            open_doubts: readiness.open_doubts,
            open_critical: readiness.open_critical,
            ready: readiness.is_ready(),
            good: readiness.is_good(),
            close_call: readiness.close_call,
            counts: readiness.counts(),
            sections: readiness
                .sections
                .iter()
                .map(|s| SectionReadinessView {
                    section_id: s.section_id,
                    basis_points: s.score.all.basis_points(),
                    others_basis_points: s.score.others.basis_points(),
                    band: s.band,
                    gate_open: s.gate_open,
                    counts: s.counts,
                    lines: s.lines.clone(),
                })
                .collect(),
            computed_at: readiness.computed_at,
            rule,
        }
    }
}

/// The Authority's and the Bid Manager's view of a whole tender.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthorityDeskView {
    pub tender: Tender,
    pub readiness: ReadinessView,
    pub rules: BidRulesView,
    pub sections: Vec<Section>,
    pub requirements: Vec<Requirement>,
    pub missing_items: Vec<MissingItem>,
    pub key_holders: Vec<KeyHolder>,
    /// What somebody called wrong in the AI's work, the settled ones included (FR-107).
    pub doubts: Vec<Doubt>,
    /// None before the first release.
    pub release: Option<ReleaseReviewsView>,
}

/// Past bids and Reference Library items offered for a requirement. No source of material
/// is wired into the desktop yet, so the type has no value and the list is always empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Material {}

/// One of a key holder's own sections and nothing else (C-11). Its readiness is the desk's for
/// this section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionWorkspaceView {
    pub tender: Tender,
    pub section: Section,
    /// Every section this key owns in the tender, the open one included.
    pub my_sections: Vec<OwnedSectionView>,
    pub readiness: SectionReadinessView,
    pub rule: ReleaseRule,
    pub requirements: Vec<Requirement>,
    pub documents: Vec<TenderDocument>,
    pub material: Vec<Material>,
    /// The items of this section's own requirements, the closed ones included.
    pub missing_items: Vec<MissingItem>,
    /// The open doubts about this section's requirements, so that nobody answers words that may be wrong.
    pub doubts: Vec<Doubt>,
    /// What this department's answers were weak in before, more than once (FR-108).
    pub recurring: Vec<Recurring>,
    /// None before the first release.
    pub release: Option<OwnReleaseView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct OwnedSectionView {
    pub section_id: SectionId,
    pub department: Department,
}

/// A page of a tender document the shell's viewer may open for this key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePage {
    pub workpack_id: WorkpackId,
    pub doc_id: DocId,
    pub page: PageNo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CriticalFieldView {
    pub kind: &'static str,
    pub value: NonEmptyText,
    pub lookalike: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceCropView {
    pub doc_id: DocId,
    pub page: PageNo,
    pub bbox: [u16; 4],
    pub width: u32,
    pub height: u32,
    pub sha256: Sha256Hex,
    pub png_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceClauseView {
    pub req_id: ReqId,
    pub clause_ref: Option<String>,
    pub quote: NonEmptyText,
    pub counts: bool,
    pub is_gate: bool,
    pub status: RequirementStatus,
    pub review_reasons: Vec<String>,
    pub critical_fields: Vec<CriticalFieldView>,
    pub crop_bbox: Option<[u16; 4]>,
}

/// Safe display view of one cited document page. Never carries a path (C-19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourcePageView {
    pub doc_id: DocId,
    pub file_name: NonEmptyText,
    pub kind: &'static str,
    pub sha256: Sha256Hex,
    pub page: PageNo,
    pub total_pages: Option<u32>,
    pub readability: ReadabilityReport,
    pub clauses: Vec<SourceClauseView>,
    /// The words of the page itself, against which a reading of the AI can be checked. `None` on a PC that did not read
    /// the file, and for a lead, whose view of a page stops at the own clauses (C-11).
    pub page_text: Option<String>,
    pub page_kind: Option<&'static str>,
    pub page_ocr_used: bool,
    pub page_ocr_confidence: Option<u8>,
    pub can_render_crop: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MilestoneView {
    pub milestone_id: MilestoneId,
    pub label: NonEmptyText,
    pub due_at: UtcMillis,
    pub department: Option<Department>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadinessPointView {
    pub at: UtcMillis,
    pub basis_points: u16,
    pub gate_open: u32,
    pub label: NonEmptyText,
    /// Why the score moved since the point before. None for the first one and for a point of another formula.
    pub change: Option<ScoreChange>,
    /// None for a point from before the app counted them.
    pub counts: Option<ItemCounts>,
    /// Which formula made the score. Two points of different ones cannot be compared.
    pub model: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeadlineChangeView {
    pub from_at: UtcMillis,
    pub from_tz: TzName,
    pub to_at: UtcMillis,
    pub to_tz: TzName,
    pub reason: NonEmptyText,
    pub changed_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadinessDetailView {
    pub documents: Vec<TenderDocument>,
    pub milestones: Vec<MilestoneView>,
    pub trend: Vec<ReadinessPointView>,
    pub deadline_changes: Vec<DeadlineChangeView>,
    pub forecast: ReadinessForecast,
    pub bid_advisory: BidAdvisory,
    pub expiring_evidence: Vec<ExpiringEvidenceAlert>,
}

#[expect(clippy::struct_excessive_bools, reason = "four independent verification checks")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SuggestionChecksView {
    pub freshness: bool,
    pub confidentiality: bool,
    pub consistency: bool,
    pub coverage: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuggestionSourceView {
    pub source_ref: NonEmptyText,
    pub title: NonEmptyText,
    pub doc_id: Option<DocId>,
    pub page: Option<PageNo>,
    pub doc_date: Option<PlainDate>,
    pub stale: bool,
    /// Whose document it is, by the names the Authority entered. None for a text that is no file of this PC.
    pub ownership: Option<&'static str>,
    /// The text that the suggestion was checked against. None for one that was saved before this was kept.
    pub passage: Option<NonEmptyText>,
    /// The Bid Manager who offered it. None for a file of the Authority's own PC.
    pub offered_by: Option<NonEmptyText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExternalMetaView {
    pub source: NonEmptyText,
    pub jurisdiction: Option<String>,
    pub effective_date: Option<PlainDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuggestionDecidedView {
    pub accepted: bool,
    pub by_person: NonEmptyText,
    pub at: UtcMillis,
    pub reason: Option<NonEmptyText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuggestionView {
    pub suggestion_id: SuggestionId,
    pub req_id: ReqId,
    pub clause_ref: Option<String>,
    pub doc_id: DocId,
    pub page: PageNo,
    pub department: Department,
    pub round: u32,
    pub anchor: NonEmptyText,
    pub original_excerpt: NonEmptyText,
    pub text: NonEmptyText,
    pub origin: Origin,
    pub external_meta: Option<ExternalMetaView>,
    pub sources: Vec<SuggestionSourceView>,
    pub checks: Option<SuggestionChecksView>,
    pub state: &'static str,
    pub decided: Option<SuggestionDecidedView>,
    /// Why the sources of an accepted text prove nothing any more. The bid is not released while one is held back.
    pub lost_proof: Option<&'static str>,
    pub refusal_reason: Option<NonEmptyText>,
    /// What the lead of the section wrote about the clause. The Authority reads it before the decision.
    pub lead: LeadInputView,
}

#[expect(clippy::struct_excessive_bools, reason = "independent facts that the screen shows one by one")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FinalPolishView {
    pub tender_id: WorkpackId,
    pub tender_title: NonEmptyText,
    pub tender_status: TenderStatus,
    pub round: u32,
    pub blocked: bool,
    pub open_gates: u32,
    pub open_doubts: u32,
    pub open_critical: u32,
    pub overall_basis_points: Option<u16>,
    pub others_basis_points: Option<u16>,
    pub overall_band: Option<Band>,
    pub ready: bool,
    pub good: bool,
    pub rule: ReleaseRule,
    /// The components on the list of the bid that no clause of the tender names.
    pub not_in_tender: Vec<NonEmptyText>,
    pub suggestions: Vec<SuggestionView>,
    pub automation_hygiene: AutomationHygieneView,
    /// None before a release, and on a PC that did not make it.
    pub bid_pack: Option<BidPackView>,
    /// Whether the local model runs now, so the Authority can ask for a suggestion.
    pub local_ai: bool,
    /// The sections whose latest draft is a file that the consistency check cannot read.
    pub unread_drafts: Vec<Department>,
    /// Whether anyone entered the organisation's names, so that its own files can be told from others.
    pub organisation_named: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScheduledAlertView {
    pub alert_id: kotev_domain::ids::Uuid7,
    pub code: &'static str,
    pub label: NonEmptyText,
    pub scheduled_at: UtcMillis,
    pub channel: Channel,
    pub recipient_person: NonEmptyText,
    pub recipient_role: Role,
    pub recipient_tz: TzName,
    pub status: &'static str,
    pub quiet_deferred_to: Option<UtcMillis>,
    pub attempt_count: u32,
    pub standby_escalated: bool,
    pub error_code: Option<NonEmptyText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeliveryAttemptView {
    pub attempt_id: kotev_domain::ids::Uuid7,
    pub attempted_at: UtcMillis,
    pub code: &'static str,
    pub channel: Channel,
    pub recipient_person: NonEmptyText,
    pub outcome: &'static str,
    pub error_code: Option<NonEmptyText>,
    pub standby_used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncIntegrityView {
    /// `None` before the first pass of the window.
    pub sync_end: Option<SyncEnd>,
    pub n_17: bool,
    pub left_out: bool,
    pub n_19: bool,
    pub clock_offset_minutes: Option<i32>,
    pub succession_unchecked: u32,
    pub workpack_store_mode: NonEmptyText,
    pub last_pass_failure: Option<ErrorCode>,
    pub n_17_objects: Vec<String>,
    pub from_a_newer_app: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlertsDeliveryView {
    pub tender_id: WorkpackId,
    pub tender_title: NonEmptyText,
    pub critical: bool,
    pub deadline: Option<Deadline>,
    pub quiet_hours_start: &'static str,
    pub quiet_hours_end: &'static str,
    /// This PC sends the reminders and logs each one. Any other PC knows only what it did itself, so it cannot say
    /// whether a reminder went out.
    pub keeps_log: bool,
    pub schedule: Vec<ScheduledAlertView>,
    pub deliveries: Vec<DeliveryAttemptView>,
    pub sync_integrity: SyncIntegrityView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DepartmentUsefulView {
    pub department: Department,
    pub useful_known: u32,
    pub useful_forgotten: u32,
    pub not_useful: u32,
    pub total_rated: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BenchmarkRunView {
    pub fixture_id: NonEmptyText,
    pub dataset_kind: &'static str,
    pub mode: NonEmptyText,
    pub requirements_scored: u32,
    pub confident_wrong_met: u32,
    pub decoy_passed: u32,
    pub decoy_total: u32,
    pub median_tok_s_hundredths: Option<u32>,
    pub peak_rss_mib: Option<u32>,
    pub brier_bp: Option<u16>,
    pub ece_bp: Option<u16>,
    pub macro_f1_bp: Option<u16>,
    pub measured_on: PlainDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelInventoryView {
    pub name: NonEmptyText,
    pub role: NonEmptyText,
    pub licence: NonEmptyText,
    pub pin_state: &'static str,
    pub sha256_prefix: Option<NonEmptyText>,
    pub size_mb: Option<u32>,
    pub status_note: NonEmptyText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PilotMetricsView {
    pub dataset_kind: &'static str,
    pub dataset_note: NonEmptyText,
    pub useful_forgotten: Vec<DepartmentUsefulView>,
    pub dept_roi_rollups: Vec<DeptRoiRollupView>,
    pub suppressed_roi_cohorts: u32,
    pub blind_test: BlindTestView,
    pub blind_scores: Vec<BlindScoreView>,
    pub benchmark_runs: Vec<BenchmarkRunView>,
    pub models: Vec<ModelInventoryView>,
    pub ai_telemetry: Vec<AiModelTelemetryView>,
    pub operational_analytics: OperationalAnalyticsView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeritageHitView {
    pub hit_id: kotev_domain::ids::Uuid7,
    pub title: NonEmptyText,
    pub excerpt: NonEmptyText,
    pub ownership: &'static str,
    pub doc_date: Option<PlainDate>,
    pub expires_on: Option<PlainDate>,
    /// Why what it states may hold no more: `expired`, `partly_expired`, `old_certificate`, `old_price` or `superseded_policy`.
    pub age: Vec<&'static str>,
    /// What its file holds that not everybody may read (FR-16).
    pub flags: BTreeSet<PrivacyFlag>,
    /// The other clients that the passage names.
    pub other_clients: BTreeSet<String>,
    /// Whether a flag of the file was not allowed, so that it cannot be evidence.
    pub is_file_held: bool,
    /// Nothing of it is used again until a person on this PC allows its file.
    pub is_held: bool,
    pub page: Option<PageNo>,
    pub rrf_score_bp: u16,
    pub lexical_rank: Option<u32>,
    pub semantic_rank: Option<u32>,
    pub content_hash: Sha256Hex,
    /// Names the passage when the Bid Manager offers it to the Authority.
    pub passage_hash: Sha256Hex,
    pub ocr_used: bool,
    pub ocr_confidence: Option<u8>,
    pub rated_useful: Option<bool>,
    pub rated_forgotten: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeritageSearchView {
    pub engine: NonEmptyText,
    pub query: String,
    pub hits: Vec<HeritageHitView>,
    /// Passages of public standards and rules that hold the same words. Nothing is attached, offered or drafted from them.
    pub library: Vec<LibraryPassageView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachEvidenceInput {
    pub tender_id: WorkpackId,
    pub req_id: ReqId,
    pub content_hash: Sha256Hex,
    pub form: EvidenceForm,
    pub doc_date: Option<PlainDate>,
    pub expires_on: Option<PlainDate>,
}

const NOT_FOUND: CommandError = CommandError::new(ErrorCode::NotFound);
const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const REFUSED: CommandError = CommandError::new(ErrorCode::Refused);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const CORRUPT: CommandError = CommandError::new(ErrorCode::Corrupt);

fn is_crop_capable_path(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "pdf" | "png" | "jpg" | "jpeg" | "tif" | "tiff")
}

#[derive(serde::Deserialize)]
struct StoredBlockSpan {
    char_start: u32,
    char_end: u32,
    bbox: Option<[f64; 4]>,
}

fn parse_stored_blocks(raw: &str) -> Result<Vec<StoredBlockSpan>, CommandError> {
    let blocks: Vec<StoredBlockSpan> = serde_json::from_str(raw).map_err(|_| CORRUPT)?;
    if blocks.iter().any(|block| block.char_start > block.char_end) {
        return Err(CORRUPT);
    }
    Ok(blocks)
}

fn parse_critical_field_views(raw: &str) -> Result<Vec<CriticalFieldView>, CommandError> {
    #[derive(serde::Deserialize)]
    struct StoredField {
        kind: String,
        value: String,
        lookalike: bool,
    }
    let parsed: Vec<StoredField> = serde_json::from_str(raw).map_err(|_| CORRUPT)?;
    parsed
        .into_iter()
        .map(|field| {
            let kind = kotev_sectionalizer::CriticalFieldKind::parse(&field.kind).ok_or(CORRUPT)?.as_str();
            let value = NonEmptyText::new(&field.value).map_err(|_| CORRUPT)?;
            Ok(CriticalFieldView { kind, value, lookalike: field.lookalike })
        })
        .collect()
}

fn sha256_file_hex(path: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read as _;

    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 16 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(hex::encode(hasher.finalize()))
}

fn unit_bbox_to_bp(raw: [f64; 4]) -> Option<[u16; 4]> {
    let mut out = [0_u16; 4];
    for (slot, value) in out.iter_mut().zip(raw) {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return None;
        }
        let scaled = (value * f64::from(NormalizedBbox::MAX)).round();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "range-checked finite value in 0..=10_000"
        )]
        {
            *slot = scaled as u16;
        }
    }
    (out[0] < out[2] && out[1] < out[3]).then_some(out)
}

fn build_source_clause_view(
    req: &Requirement,
    stored_review: Option<&kotev_app::ports::StoredRequirementReview>,
    page_index: Option<&kotev_sectionalizer::PageText>,
    blocks: &[StoredBlockSpan],
) -> Result<SourceClauseView, CommandError> {
    let (review_reasons, critical_fields) = if let Some(rev) = stored_review {
        (rev.reasons.clone(), parse_critical_field_views(&rev.critical_fields_json)?)
    } else {
        let detected = kotev_sectionalizer::detect_critical_fields(req.quote.as_str());
        let mut reasons = Vec::new();
        if detected.iter().any(|field| field.lookalike) {
            reasons.push("critical_field_lookalike".to_owned());
        }
        let fields = detected
            .into_iter()
            .map(|field| {
                Ok(CriticalFieldView {
                    kind: field.kind.as_str(),
                    value: NonEmptyText::new(&field.value).map_err(|_| CORRUPT)?,
                    lookalike: field.lookalike,
                })
            })
            .collect::<Result<Vec<_>, CommandError>>()?;
        (reasons, fields)
    };
    let crop_bbox = page_index.and_then(|index| clause_crop_bbox(req.quote.as_str(), index, blocks));
    Ok(SourceClauseView {
        req_id: req.req_id,
        clause_ref: req.clause_ref.clone(),
        quote: req.quote.clone(),
        counts: req.counts(),
        is_gate: req.is_gate(),
        status: req.status,
        review_reasons,
        critical_fields,
        crop_bbox,
    })
}

fn clause_crop_bbox(
    quote: &str,
    page_index: &kotev_sectionalizer::PageText,
    blocks: &[StoredBlockSpan],
) -> Option<[u16; 4]> {
    let (raw_start, raw_end) = page_index.find_char_span(quote)?;
    let char_start = u32::try_from(raw_start).ok()?;
    let char_end = u32::try_from(raw_end).ok()?;
    let mut union: Option<[u16; 4]> = None;
    for block in blocks {
        if block.char_start < char_end
            && char_start < block.char_end
            && let Some(raw_bbox) = block.bbox
            && let Some(bp) = unit_bbox_to_bp(raw_bbox)
        {
            union = Some(match union {
                None => bp,
                Some([x0, y0, x1, y1]) => [x0.min(bp[0]), y0.min(bp[1]), x1.max(bp[2]), y1.max(bp[3])],
            });
        }
    }
    union
}

/// The saved scores as points of the chart: the one without the gates, or the one over everything.
fn trend_of(snapshots: &[TenderReadinessPoint], by_others: bool) -> Result<Vec<ReadinessPointView>, CommandError> {
    let mut before = None;
    snapshots
        .iter()
        .enumerate()
        .filter_map(|(i, snap)| Some((i, snap, if by_others { snap.others_bp? } else { snap.score_bp })))
        .map(|(i, snap, basis_points)| -> Result<ReadinessPointView, CommandError> {
            // The parts were split by the rule of that day. Only those that add up to the step on this chart
            // explain it.
            let step = before.replace(basis_points).map(|before| i32::from(basis_points) - i32::from(before));
            Ok(ReadinessPointView {
                at: snap.computed_at,
                basis_points,
                // Points from before the count was kept say only that the bid was blocked.
                gate_open: snap.open_gates.unwrap_or_else(|| u32::from(snap.blocked)),
                label: non_empty(&format!("Compliance Rail snapshot #{}", i + 1))?,
                change: snap.change.filter(|change| Some(change.total()) == step),
                counts: snap.counts,
                model: snap.model,
            })
        })
        .collect()
}

impl App {
    /// The key holder signed in on this PC.
    pub fn session(&self) -> Result<SessionView, CommandError> {
        let actor = self.actor()?;
        let current = self.current_tender()?;
        let department = current.as_ref().and_then(|state| owned_department(state, actor.key_id));
        Ok(SessionView {
            key_id: actor.key_id,
            person: self.display_person(actor.key_id, actor.role, department)?,
            role: actor.role,
            department,
            time_zone: self.time_zone.clone(),
            current_tender_id: current.and_then(|state| state.tender.map(|t| t.tender_id)),
        })
    }

    pub fn sync_status(&self) -> Result<SyncStatusView, CommandError> {
        Ok(SyncStatusView {
            last_synced_at: self.last_synced_at()?,
            online: self.workpack_folder_reachable(),
            last_pass: self.lock_last_pass().clone(),
            unsent: self.store.unsent_events()?,
        })
    }

    /// The whole tender, for the Authority and the Bid Manager only.
    pub fn authority_desk(&self, tender_id: WorkpackId) -> Result<AuthorityDeskView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let tender = state.tender.clone().ok_or(NOT_FOUND)?;
        Ok(AuthorityDeskView {
            tender,
            readiness: self.readiness(&state),
            rules: BidRulesView::of(&state, self.rules_of_the_last_bid(&state)?),
            sections: state.sections.values().cloned().collect(),
            requirements: state.requirements.values().cloned().collect(),
            missing_items: state.missing_items.values().cloned().collect(),
            key_holders: self.key_holders(&state)?,
            doubts: state.doubts.values().cloned().collect(),
            release: release_reviews(&state),
        })
    }

    /// One section the signed-in key owns, its requirements and the documents they cite: the one
    /// asked for, or the first. A section of another key is not found, whatever the interface asks
    /// for (C-11).
    pub fn my_section(
        &self,
        tender_id: WorkpackId,
        section_id: Option<SectionId>,
    ) -> Result<SectionWorkspaceView, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let tender = state.tender.clone().ok_or(NOT_FOUND)?;
        let mut section = match section_id {
            Some(asked) => owned_section(&state, key_id, asked)?,
            None => owned_sections(&state, key_id).next().ok_or(NOT_FOUND)?,
        }
        .clone();
        let requirements = section_requirements(&state, section.section_id);
        let documents = cited_documents(&state, &requirements)?;
        let own_req =
            |req_id| state.requirements.get(req_id).is_some_and(|r: &Requirement| r.section_id == section.section_id);
        let missing_items = state.missing_items.values().filter(|item| own_req(&item.req_id)).cloned().collect();
        let doubts = state.open_doubts().filter(|doubt| own_req(&doubt.req_id)).cloned().collect();
        let my_sections = owned_sections(&state, key_id)
            .map(|s| OwnedSectionView { section_id: s.section_id, department: s.department })
            .collect();
        if matches!(
            section.status,
            kotev_domain::tender::SectionStatus::Published
                | kotev_domain::tender::SectionStatus::WithAuthority
                | kotev_domain::tender::SectionStatus::Reviewed
        ) && !self.store.section_publishable(section.section_id)?
        {
            section.status = kotev_domain::tender::SectionStatus::Drafting;
        }
        if section.status == kotev_domain::tender::SectionStatus::WithAuthority
            && !self.actor()?.is_authority()
            && !self.status_visible()?
        {
            section.status = kotev_domain::tender::SectionStatus::Published;
        }
        let mut recurring = self.quality_learning(tender_id, &state)?.recurring;
        recurring.retain(|found| found.department == section.department);
        let ReadinessView { sections, rule, .. } = self.readiness(&state);
        let readiness = sections.into_iter().find(|s| s.section_id == section.section_id).ok_or(NOT_FOUND)?;
        Ok(SectionWorkspaceView {
            release: own_release(&state, section.section_id),
            tender,
            section,
            my_sections,
            readiness,
            rule,
            requirements,
            documents,
            material: Vec::new(),
            missing_items,
            doubts,
            recurring,
        })
    }

    fn readiness(&self, state: &TenderState) -> ReadinessView {
        readiness_at(state, self.clock.now())
    }

    /// Checks that this key may open a page of a tender document. The shell's viewer opens it;
    /// the interface never sees the file.
    pub fn open_source(&self, doc_id: DocId, page: PageNo) -> Result<SourcePage, CommandError> {
        let actor = self.actor()?;
        for workpack_id in self.workpacks()? {
            let state = self.service.view(workpack_id)?.state;
            let Some(document) = state.documents.get(&doc_id) else { continue };
            if live(&state).is_none() {
                return Err(CommandError::new(ErrorCode::Shredded));
            }
            let visible =
                actor.runs_the_bid() || visible_requirements(&state, actor.key_id)?.iter().any(|r| r.doc_id == doc_id);
            if !visible {
                return Err(NOT_ALLOWED);
            }
            if document.pages.is_some_and(|pages| page.get() > pages) {
                return Err(CommandError::new(ErrorCode::Invalid));
            }
            return Ok(SourcePage { workpack_id, doc_id, page });
        }
        Err(NOT_FOUND)
    }

    /// Safe display view of a cited document page. Never returns a file path (C-19) and never
    /// reveals another department's clauses or statuses to a department lead (C-11).
    pub fn source_page(&self, doc_id: DocId, page: PageNo) -> Result<SourcePageView, CommandError> {
        let actor = self.actor()?;
        let opened = self.open_source(doc_id, page)?;
        let state = self.service.view(opened.workpack_id)?.state;
        let document = display_only(state.documents.get(&doc_id).ok_or(NOT_FOUND)?)?;
        let runs_the_bid = actor.runs_the_bid();
        let allowed_reqs: Option<BTreeSet<ReqId>> = if runs_the_bid {
            None
        } else {
            let mine = visible_requirements(&state, actor.key_id)?;
            if !mine.iter().any(|r| r.doc_id == doc_id && r.page == page) {
                return Err(NOT_ALLOWED);
            }
            Some(mine.into_iter().map(|r| r.req_id).collect())
        };
        let reviews = self.store.requirement_reviews_for_doc(opened.workpack_id, doc_id)?;
        let provenance =
            if runs_the_bid { self.store.tender_page_provenance(opened.workpack_id, doc_id, page)? } else { None };
        let can_render_crop = runs_the_bid
            && self
                .resolve_crop_candidates(opened.workpack_id, doc_id, &document.sha256)?
                .into_iter()
                .any(|path| path.is_file());
        let parsed_blocks = match provenance.as_ref().and_then(|prov| prov.blocks_json.as_deref()) {
            Some(raw) => parse_stored_blocks(raw)?,
            None => Vec::new(),
        };
        let page_index = if can_render_crop {
            provenance.as_ref().map(|prov| kotev_sectionalizer::PageText::new(&prov.text))
        } else {
            None
        };
        let clauses: Vec<SourceClauseView> = state
            .requirements
            .values()
            .filter(|r| {
                r.is_live()
                    && (r.doc_id, r.page) == (doc_id, page)
                    && allowed_reqs.as_ref().is_none_or(|ids| ids.contains(&r.req_id))
            })
            .map(|r| build_source_clause_view(r, reviews.get(&r.req_id), page_index.as_ref(), &parsed_blocks))
            .collect::<Result<Vec<_>, CommandError>>()?;
        let (page_text, page_kind, page_ocr_used, page_ocr_confidence) = match provenance {
            Some(prov) => (Some(prov.text), Some(prov.page_kind.as_str()), prov.ocr_used, prov.ocr_confidence),
            None => (None, None, false, None),
        };
        let kind = match document.kind {
            DocKind::Main => "main",
            DocKind::Annex => "annex",
            DocKind::Addendum { .. } => "addendum",
        };
        Ok(SourcePageView {
            doc_id,
            file_name: document.file_name,
            kind,
            sha256: document.sha256,
            page,
            total_pages: document.pages,
            readability: document.readability,
            clauses,
            page_text,
            page_kind,
            page_ocr_used,
            page_ocr_confidence,
            can_render_crop,
        })
    }

    /// Renders a local source crop image for an Authority or Bid Manager (C-11, C-19).
    /// Resolves paths strictly from encrypted local state and verifies SHA-256 before and after rendering.
    pub fn render_source_crop(
        &self,
        doc_id: DocId,
        page: PageNo,
        bbox: NormalizedBbox,
        max_width: Option<u32>,
    ) -> Result<SourceCropView, CommandError> {
        let actor = self.actor()?;
        if !actor.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let opened = self.open_source(doc_id, page)?;
        if max_width.is_some_and(|w| !(64..=1_600).contains(&w)) {
            return Err(INVALID);
        }
        let state = self.service.view(opened.workpack_id)?.state;
        let document = display_only(state.documents.get(&doc_id).ok_or(NOT_FOUND)?)?;
        let candidates = self.resolve_crop_candidates(opened.workpack_id, doc_id, &document.sha256)?;
        let mut saw_hash_mismatch = false;
        let mut chosen = None;
        for candidate in candidates {
            if !candidate.is_file() {
                continue;
            }
            let Ok(actual) = sha256_file_hex(&candidate) else { continue };
            if actual == document.sha256.as_str() {
                chosen = Some(candidate);
                break;
            }
            saw_hash_mismatch = true;
        }
        let Some(chosen_path) = chosen else {
            return Err(if saw_hash_mismatch { CommandError::new(ErrorCode::Conflict) } else { NOT_FOUND });
        };
        let worker = self.worker_client().ok_or_else(|| CommandError::new(ErrorCode::Unavailable))?;
        let rendered = worker.render_crop(&chosen_path, page, bbox, max_width)?;
        let after = sha256_file_hex(&chosen_path).map_err(|_| CommandError::new(ErrorCode::Conflict))?;
        if after != document.sha256.as_str() {
            return Err(CommandError::new(ErrorCode::Conflict));
        }
        Ok(SourceCropView {
            doc_id,
            page,
            bbox: [bbox.x0(), bbox.y0(), bbox.x1(), bbox.y1()],
            width: rendered.width,
            height: rendered.height,
            sha256: rendered.sha256,
            png_base64: base64::engine::general_purpose::STANDARD.encode(&rendered.png_bytes),
        })
    }

    fn resolve_crop_candidates(
        &self,
        tender_id: WorkpackId,
        doc_id: DocId,
        expected_sha: &Sha256Hex,
    ) -> Result<Vec<std::path::PathBuf>, CommandError> {
        let mut out = Vec::new();
        if let Some((stored_path, stored_sha)) = self.store.tender_source_path(tender_id, doc_id)?
            && stored_sha == *expected_sha
        {
            let path = std::path::PathBuf::from(stored_path);
            if is_crop_capable_path(&path) {
                out.push(path);
            }
        }
        for indexed in self.store.file_paths_with_hash(expected_sha)? {
            let path = std::path::PathBuf::from(indexed);
            if is_crop_capable_path(&path) && !out.contains(&path) {
                out.push(path);
            }
        }
        Ok(out)
    }

    /// Documents, milestones, deadline changes and readiness trend for Readiness Detail.
    pub fn readiness_detail(&self, tender_id: WorkpackId) -> Result<ReadinessDetailView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let documents = state.documents.values().map(display_only).collect::<Result<Vec<_>, _>>()?;
        let milestones = state
            .milestones
            .values()
            .map(|m| MilestoneView {
                milestone_id: m.milestone_id,
                label: m.name.clone(),
                due_at: m.due_at,
                department: None,
            })
            .collect();
        let deadline_changes = state
            .deadline_changes
            .iter()
            .map(|c| -> Result<DeadlineChangeView, CommandError> {
                Ok(DeadlineChangeView {
                    from_at: c.old.at,
                    from_tz: c.old.tz.clone(),
                    to_at: c.new.at,
                    to_tz: c.new.tz.clone(),
                    reason: non_empty("Deadline revised by Authority")?,
                    changed_at: c.changed_at,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let now = self.clock.now();
        let rule = state.rules.release;
        let domain_readiness = Rail.compute(&state, now);
        let readiness = ReadinessView::of(&domain_readiness, rule);
        let gate_open: u32 = readiness.sections.iter().map(|s| s.gate_open).sum();
        let persisted_snapshots = self.store.tender_readiness_snapshots(tender_id)?;
        // The history and the forecast follow the score that the rule of the bid asks for.
        let by_others = matches!(rule, ReleaseRule::Others(_)) && readiness.others_basis_points.is_some();
        let score_now = if by_others { readiness.others_basis_points } else { readiness.basis_points };
        let trend = if persisted_snapshots.is_empty() {
            match score_now {
                Some(basis_points) => vec![ReadinessPointView {
                    at: readiness.computed_at,
                    basis_points,
                    gate_open,
                    label: non_empty("Latest Compliance Rail pass")?,
                    change: None,
                    counts: Some(readiness.counts),
                    model: READINESS_MODEL,
                }],
                None => Vec::new(),
            }
        } else {
            trend_of(&persisted_snapshots, by_others)?
        };
        let samples: Vec<SnapshotSample> = persisted_snapshots
            .iter()
            // A new formula moves every score, and nobody worked that day.
            .filter(|s| s.model == READINESS_MODEL)
            .filter_map(|s| {
                let score_bp = if by_others { s.others_bp? } else { s.score_bp };
                Some(SnapshotSample { computed_at: s.computed_at, score_bp, blocked: s.blocked })
            })
            .collect();
        let deadline_at = state.tender.as_ref().and_then(|t| t.confirmed.as_ref()).map(|c| c.deadline.at);
        // Where nothing but gates counts, no score has to be reached, and no score says when a gate closes.
        let only_gates = matches!(rule, ReleaseRule::Others(_)) && readiness.others_basis_points.is_none();
        let target_bp = if only_gates { 0 } else { rule.threshold().get() };
        let is_held = readiness.blocked || readiness.open_critical > 0 || readiness.open_doubts > 0;
        let forecast = forecast_readiness(&samples, score_now, target_bp, is_held, deadline_at, now);
        let history: Vec<HistoricalOutcomeSample> = self
            .store
            .success_logs()?
            .into_iter()
            .map(|s| HistoricalOutcomeSample {
                score_bps: s.score_bps,
                won: s.outcome == TenderOutcome::Won,
                decided: matches!(s.outcome, TenderOutcome::Won | TenderOutcome::Lost),
            })
            .collect();
        let advisory = bid_advisory(&state, &domain_readiness, &history, now);
        let expiring = expiring_evidence(&state, state.today(now), 30);
        Ok(ReadinessDetailView {
            documents,
            milestones,
            trend,
            deadline_changes,
            forecast,
            bid_advisory: advisory,
            expiring_evidence: expiring,
        })
    }

    /// Final Polish state for the Authority (C-10), reading persisted local suggestions.
    pub fn final_polish(&self, tender_id: WorkpackId) -> Result<FinalPolishView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let tender = state.tender.clone().ok_or(NOT_FOUND)?;
        let readiness = self.readiness(&state);
        let open_gates = readiness.sections.iter().map(|s| s.gate_open).sum();
        let released = matches!(tender.status, TenderStatus::Approved | TenderStatus::Submitted);
        let (stored, steps) = self.store.suggestion_record(tender_id)?;
        let sources = self.whose_sources(tender_id, &state, &stored)?;
        let offering = self.who_offered(&stored)?;
        let leads = self.lead_inputs(tender_id, &state, stored.iter().map(|item| item.req_id))?;
        let mut suggestions = Vec::with_capacity(stored.len());
        for item in stored {
            let decided = steps.iter().rfind(|step| step.suggestion_id == item.suggestion_id);
            let decided = decided.map(|step| self.decided_view(step)).transpose()?.flatten();
            let Some(lead) = leads.get(&item.req_id).cloned() else { continue };
            suggestions.extend(build_suggestion_view(&state, item, decided, lead, released, &sources, &offering)?);
        }
        let automation_hygiene = self.build_operational_analytics_view(tender_id)?.automation_hygiene;
        Ok(FinalPolishView {
            tender_id: tender.tender_id,
            tender_title: tender.title,
            tender_status: tender.status,
            round: polish_round(&state),
            blocked: readiness.blocked,
            open_gates,
            open_doubts: readiness.open_doubts,
            open_critical: readiness.open_critical,
            overall_basis_points: readiness.basis_points,
            others_basis_points: readiness.others_basis_points,
            overall_band: readiness.band,
            ready: readiness.ready,
            good: readiness.good,
            rule: readiness.rule,
            not_in_tender: not_in_tender(&state),
            suggestions,
            automation_hygiene,
            bid_pack: self.bid_pack_view(tender_id, &state)?,
            local_ai: self.generator_client(Duration::from_secs(1)).is_some(),
            unread_drafts: self.draft_texts(tender_id, &state)?.unread,
            organisation_named: !self.organisation_names()?.is_empty(),
        })
    }

    /// The people who offered a source of one of these suggestions.
    fn who_offered(&self, items: &[StoredSuggestion]) -> Result<BTreeMap<KeyId, NonEmptyText>, CommandError> {
        let keys: BTreeSet<KeyId> = items.iter().flat_map(|item| &item.sources).filter_map(|s| s.offered_by).collect();
        keys.into_iter().map(|key| Ok((key, self.display_person(key, Role::BidManager, None)?))).collect()
    }

    /// The decision that stands, or none after it was taken back.
    fn decided_view(&self, step: &SuggestionStep) -> Result<Option<SuggestionDecidedView>, CommandError> {
        if step.kind == StepKind::TakenBack {
            return Ok(None);
        }
        let by_person = match step.by {
            Some(key_id) => self.display_person(key_id, Role::Authority, None)?,
            None => self.authority_display()?,
        };
        let accepted = step.kind == StepKind::Accepted;
        Ok(Some(SuggestionDecidedView { accepted, by_person, at: step.at, reason: step.reason.clone() }))
    }

    /// Records the Authority's decision on one Final Polish suggestion (C-09, C-10). Every text that goes into the
    /// bid has a reason, which the lead of the section reads with the release.
    pub fn decide_suggestion(
        &self,
        tender_id: WorkpackId,
        suggestion_id: SuggestionId,
        accepted: bool,
        reason: &str,
    ) -> Result<FinalPolishView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let turn = self.bid_text.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, state) = self.tender(tender_id)?;
        require_before_release(&state)?;
        let stored = self.store.suggestions_for_tender(tender_id)?;
        let item = stored.iter().find(|s| s.suggestion_id == suggestion_id).ok_or(NOT_FOUND)?;
        if item.decision != SuggestionDecision::Proposed || !clause_stands(&state, item.req_id) {
            return Err(REFUSED);
        }
        if accepted && (item.sources.is_empty() || !item.checks.all_passed()) {
            return Err(REFUSED);
        }
        if state.found_wrong(item.req_id, &item.text) {
            return Err(REFUSED);
        }
        if accepted && no_proof(item, &self.whose_sources(tender_id, &state, std::slice::from_ref(item))?).is_some() {
            return Err(REFUSED);
        }
        let reason = NonEmptyText::new(reason).ok();
        if accepted && reason.is_none() {
            return Err(INVALID);
        }
        let kind = if accepted { StepKind::Accepted } else { StepKind::Rejected };
        self.record_step(&state, item, kind, reason)?;
        drop(turn);
        self.final_polish(tender_id)
    }

    /// The accepted texts that go into the bid. One for a clause that an addendum replaced stays out, and so does
    /// one that the Authority struck. There are none while a source of one of them is held back (ADR-0092).
    fn accepted_texts(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
    ) -> Result<Vec<kotev_store::StoredSuggestion>, CommandError> {
        let mut stored = self.store.suggestions_for_tender(tender_id)?;
        stored.retain(|s| {
            s.decision == SuggestionDecision::Accepted
                && clause_stands(state, s.req_id)
                && !state.found_wrong(s.req_id, &s.text)
        });
        if !self.whose_sources(tender_id, state, &stored)?.held.is_empty() {
            return Err(CommandError::new(ErrorCode::HeldBack));
        }
        Ok(stored)
    }

    /// Releases the bid once every mandatory gate is closed and the score reaches the rule of the bid (C-10, FR-21, FR-35, FR-36, FR-41, UC-09, E-04).
    pub fn release_bid(&self, tender_id: WorkpackId) -> Result<FinalPolishView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        // No PC holds the score of an approval against the rule again, so it has to count what the leads sent last. A
        // sync can take something in while this runs, so the rule is asked again of the state that each event is added
        // to, at the time of the event.
        let actor = self.actor_after_first_pull(tender_id)?;
        // The Bid Manager can have held a file back a minute ago. Without the folder, what this PC took in last counts.
        let _ = self.collect_offers(Some(tender_id), None);
        let bid_turn = self.bid_text.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, state) = self.tender(tender_id)?;
        if !self.readiness(&state).ready {
            return Err(REFUSED);
        }
        let round = state
            .round_in_progress
            .map_or_else(|| state.approvals.iter().map(|a| a.round).max().unwrap_or(0).saturating_add(1), |r| r.round);
        can_carry(&self.insertions(tender_id, &self.accepted_texts(tender_id, &state)?)?)?;
        if state.round_in_progress.is_none() {
            let import = EventBody::ImportedForPolish(ImportedForPolish { round });
            self.service.execute_when(tender_id, &actor, import, &|state, at| readiness_at(state, at).ready)?;
        }
        // From the import on no lead changes a section, so the bid is put together from what stands now.
        let (_, state) = self.tender(tender_id)?;
        let tender = state.tender.as_ref().ok_or(NOT_FOUND)?;
        let accepted = self.accepted_texts(tender_id, &state)?;
        let now = self.clock.now();
        let title = tender.title.as_str();
        let pack = self.assemble_bid_pack(tender_id, &state, title, round, &accepted)?;
        let outputs = pack.outputs.clone();
        // Stored first: an approval whose bid pack is missing could not be released again.
        self.store_bid_pack(tender_id, title, round, pack)?;
        let approval_id = self.ids.next().into();
        let change_count = u32::try_from(accepted.len()).unwrap_or(u32::MAX);
        let insertions = self.insertions(tender_id, &accepted)?;
        let release = EventBody::ApprovalReleased(ApprovalReleased {
            approval_id,
            round,
            change_count,
            acknowledged_gaps: BTreeSet::new(),
            outputs,
            insertions,
        });
        // Since the bid was put together, an addendum can have replaced a clause, somebody moved one, and somebody held
        // back what a text rests on, for example with the name of a client.
        let is_the_same = |now: &TenderState| now.requirements == state.requirements && now.sections == state.sections;
        let may_go_out = |now: &TenderState| is_the_same(now) && self.accepted_texts(tender_id, now).is_ok();
        let turn = self.what_is_held.lock().unwrap_or_else(PoisonError::into_inner);
        let released = self
            .service
            .execute_when(tender_id, &actor, release, &|now, at| may_go_out(now) && readiness_at(now, at).ready);
        drop(turn);
        if released.is_err() {
            self.accepted_texts(tender_id, &state)?;
        }
        released?;
        self.tell_of_the_release(tender_id, &state, tender.title.as_str(), round, change_count, now);
        drop(bid_turn);
        self.final_polish(tender_id)
    }

    fn tell_of_the_release(
        &self,
        tender_id: WorkpackId,
        state: &TenderState,
        title: &str,
        round: u32,
        change_count: u32,
        now: UtcMillis,
    ) {
        let alert = InAppAlert {
            alert_id: self.ids.next(),
            tender_id: Some(tender_id),
            code: "N-10".to_owned(),
            recipient_key: None,
            summary: format!("Release approved for {title} (round {round}, {change_count} insertions)"),
            created_at: now,
            acknowledged_at: None,
            dedupe_key: format!("N-10/{tender_id}/{round}"),
        };
        let _ = self.store.record_in_app_alert(&alert);
        for section in state.sections.values() {
            let review = InAppAlert {
                alert_id: self.ids.next(),
                tender_id: Some(tender_id),
                code: "N-11".to_owned(),
                recipient_key: Some(section.owner_key_id),
                summary: format!("Review the approved release for {title}"),
                created_at: now,
                acknowledged_at: None,
                dedupe_key: review_alert_key(tender_id, round, section.section_id),
            };
            let _ = self.store.record_in_app_alert(&review);
        }
    }

    fn persisted_alerts_and_deliveries(
        &self,
        state: &TenderState,
        persisted: Vec<kotev_deadline::plan::NotificationRow>,
        holders: &BTreeMap<KeyId, KeyHolder>,
        authority_person: &NonEmptyText,
    ) -> Result<(Vec<ScheduledAlertView>, Vec<DeliveryAttemptView>), CommandError> {
        let now = self.clock.now();
        let zones: BTreeMap<KeyId, TzName> = self
            .store
            .notification_addresses()?
            .into_iter()
            .filter_map(|row| Some((row.recipient_key, TzName::parse(&row.time_zone).ok()?)))
            .collect();
        let mut schedule = Vec::with_capacity(persisted.len());
        let mut deliveries = Vec::new();
        for row in persisted {
            let code = match row.slot.reminder {
                Reminder::Deadline => "N-01",
                Reminder::Milestone(_) => "N-03",
            };
            let label = match row.slot.reminder {
                Reminder::Deadline => non_empty("Submission deadline reminder")?,
                Reminder::Milestone(mid) => {
                    state.milestones.get(&mid).map_or(non_empty("Milestone reminder")?, |m| m.name.clone())
                }
            };
            let recipient_role = holders.get(&row.slot.recipient).map_or(Role::Authority, |h| h.role);
            let recipient_person = holders
                .get(&row.slot.recipient)
                .and_then(|h| NonEmptyText::new(&h.person).ok())
                .unwrap_or_else(|| authority_person.clone());
            let logged = self.reminder_log(row.notification_id)?;
            let attempt_count = u32::try_from(logged.len()).unwrap_or(u32::MAX);
            let (status, standby_escalated) = match row.status.as_of(now) {
                NotificationStatus::Scheduled => ("scheduled", false),
                NotificationStatus::Sending { .. } | NotificationStatus::Sent => ("sent", false),
                NotificationStatus::Delivered => ("delivered", false),
                NotificationStatus::Failed { .. } => ("failed", false),
                NotificationStatus::Escalated => ("failed", true),
                NotificationStatus::Cancelled => ("cancelled", false),
            };
            let last_error = logged.last().and_then(|a| match &a.outcome {
                Ok(_) => None,
                Err(_) if a.route.is_none() => Some("NO_ROUTE"),
                Err(_) => Some("DELIVERY_FAILED"),
            });
            for attempt in logged {
                let (outcome, error_code, standby_used) = match &attempt.outcome {
                    Ok(_) => ("sent", None, false),
                    Err(_) if attempt.route.is_none() => ("escalated_desk", Some(non_empty("NO_ROUTE")?), true),
                    Err(_) => ("failed", Some(non_empty("DELIVERY_FAILED")?), false),
                };
                deliveries.push(DeliveryAttemptView {
                    attempt_id: self.ids.next(),
                    attempted_at: attempt.at,
                    code,
                    channel: row.slot.channel,
                    recipient_person: recipient_person.clone(),
                    outcome,
                    error_code,
                    standby_used,
                });
            }
            schedule.push(ScheduledAlertView {
                alert_id: row.notification_id.get(),
                code,
                label,
                scheduled_at: row.slot.scheduled_at,
                channel: row.slot.channel,
                recipient_person,
                recipient_role,
                recipient_tz: zones.get(&row.slot.recipient).unwrap_or(&self.time_zone).clone(),
                status,
                quiet_deferred_to: None,
                attempt_count,
                standby_escalated,
                error_code: last_error.map(non_empty).transpose()?,
            });
        }
        Ok((schedule, deliveries))
    }

    /// Reminder schedule, privacy-safe delivery log (C-12) and sync integrity alerts.
    pub fn alerts_delivery(&self, tender_id: WorkpackId) -> Result<AlertsDeliveryView, CommandError> {
        let actor = self.actor()?;
        if !actor.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let tender = state.tender.clone().ok_or(NOT_FOUND)?;
        let holders: BTreeMap<KeyId, KeyHolder> =
            self.key_holders(&state)?.into_iter().map(|h| (h.key_id, h)).collect();
        let authority_person = self.authority_display()?;
        let persisted = self.reminders(tender_id)?;
        let (mut schedule, deliveries) = if persisted.is_empty() {
            let mut schedule = Vec::new();
            let active =
                matches!(tender.status, TenderStatus::Open | TenderStatus::WithAuthority | TenderStatus::Approved);
            if active && let Some(confirmed) = tender.confirmed.as_ref() {
                for scheduled_at in deadline_reminder_times(&confirmed.deadline, &self.time_zone) {
                    schedule.push(ScheduledAlertView {
                        alert_id: self.ids.next(),
                        code: "N-01",
                        label: non_empty("Submission deadline reminder")?,
                        scheduled_at,
                        channel: Channel::InApp,
                        recipient_person: authority_person.clone(),
                        recipient_role: Role::Authority,
                        recipient_tz: self.time_zone.clone(),
                        status: "scheduled",
                        quiet_deferred_to: None,
                        attempt_count: 0,
                        standby_escalated: false,
                        error_code: None,
                    });
                }
            }
            (schedule, Vec::new())
        } else {
            self.persisted_alerts_and_deliveries(&state, persisted, &holders, &authority_person)?
        };
        let keeps_log = actor.is_authority();
        if !keeps_log {
            // Without the log nothing tells a cancelled reminder from a planned one.
            schedule.retain(|row| row.status != "cancelled");
        }
        let last_pass = self.lock_last_pass().clone();
        let clock_offset_minutes = (*self.lock_last_clock_offset())
            .map(|ms| i32::try_from(ms / 60_000).unwrap_or(if ms >= 0 { i32::MAX } else { i32::MIN }));
        let store_mode = if self.place.is_hosted() { "hosted_api" } else { "shared_folder" };
        let sync_integrity = SyncIntegrityView {
            sync_end: last_pass.as_ref().map(|p| p.sync_end),
            n_17: last_pass.as_ref().is_some_and(|p| p.n_17),
            left_out: last_pass.as_ref().is_some_and(|p| p.left_out),
            n_19: last_pass.as_ref().is_some_and(|p| p.n_19),
            clock_offset_minutes,
            succession_unchecked: last_pass
                .as_ref()
                .and_then(|p| u32::try_from(p.succession_unchecked).ok())
                .unwrap_or(0),
            workpack_store_mode: non_empty(store_mode)?,
            last_pass_failure: last_pass.as_ref().and_then(|p| p.failure.map(|f| f.code)),
            from_a_newer_app: last_pass.as_ref().map_or(0, |p| p.from_a_newer_app),
            n_17_objects: last_pass.map_or_default(|p| p.n_17_objects),
        };
        Ok(AlertsDeliveryView {
            tender_id: tender.tender_id,
            tender_title: tender.title,
            critical: tender.critical,
            deadline: tender.confirmed.map(|c| c.deadline),
            quiet_hours_start: "21:00",
            quiet_hours_end: "07:00",
            keeps_log,
            schedule,
            deliveries,
            sync_integrity,
        })
    }

    /// Pilot metrics, FR-105 ratings, FR-100 blind tests, k-anonymous ROI rollups,
    /// verified local AI model inventory, and operational telemetry.
    pub fn pilot_metrics(&self, tender_id: WorkpackId) -> Result<PilotMetricsView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let (_, state) = self.tender(tender_id)?;
        let ai_telemetry = self.build_ai_telemetry_views()?;
        let models = build_model_inventory(&ai_telemetry)?;
        let useful_forgotten = self
            .store
            .match_ratings(tender_id)?
            .into_iter()
            .filter_map(|r| {
                let dept = parse_department_name(&r.department)?;
                Some(DepartmentUsefulView {
                    department: dept,
                    useful_known: r.useful.saturating_sub(r.forgotten),
                    useful_forgotten: r.forgotten,
                    not_useful: r.total.saturating_sub(r.useful),
                    total_rated: r.total,
                })
            })
            .collect::<Vec<_>>();
        let (dept_roi_rollups, suppressed_roi_cohorts) = self.build_dept_roi_rollups()?;
        let blind_test = self.blind_test_view(tender_id, &state)?;
        let blind_scores: Vec<BlindScoreView> =
            self.store.blind_scores()?.into_iter().map(BlindScoreView::from).collect();
        let benchmark_runs = build_benchmark_runs(self.store.eval_runs()?)?;
        let operational_analytics = self.build_operational_analytics_view(tender_id)?;
        let has_pilot_evidence = !useful_forgotten.is_empty()
            || !blind_scores.is_empty()
            || !dept_roi_rollups.is_empty()
            || benchmark_runs.iter().any(|r| r.dataset_kind == "pilot");
        let dataset_note = if has_pilot_evidence {
            "Live pilot ratings, scores of blind tests, or imported pilot benchmarks from this PC. Any benchmark row labelled Synthetic reflects golden test fixtures, never live bids."
        } else {
            "No live pilot ratings or scores of blind tests recorded on this PC yet. Model manifest rows reflect kotev_ai::MANIFEST; benchmark rows explicitly disclose Synthetic vs Pilot provenance."
        };
        Ok(PilotMetricsView {
            dataset_kind: if has_pilot_evidence { "pilot" } else { "synthetic" },
            dataset_note: non_empty(dataset_note)?,
            useful_forgotten,
            dept_roi_rollups,
            suppressed_roi_cohorts,
            blind_test,
            blind_scores,
            benchmark_runs,
            models,
            ai_telemetry,
            operational_analytics,
        })
    }

    /// In-app alerts this key may see for one tender. A department lead has no Operations screen.
    pub fn my_in_app_alerts(&self, tender_id: WorkpackId) -> Result<Vec<InAppAlertView>, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let due = reviews_due(&state, tender_id, key_id);
        Ok(self
            .alerts_that_hold(tender_id, &state)?
            .into_iter()
            .filter(|alert| alert.recipient_key.is_none() || alert.recipient_key == Some(key_id))
            .filter(|alert| alert.code != "N-11" || due.contains(&alert.dedupe_key))
            .map(|alert| InAppAlertView { code: alert.code, summary: alert.summary, created_at: alert.created_at })
            .collect())
    }

    /// Hybrid heritage search over this PC's local FTS5 + sqlite-vec index (C-11, C-19, FR-60).
    pub fn heritage_search(&self, tender_id: WorkpackId, query: &str) -> Result<HeritageSearchView, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        // A key holder searches this PC's own index. The Authority and the Bid Manager own no
        // section, and they still search the files on their own PC (FR-84).
        let saved_ratings = self.ratings_for_search(&state, key_id, tender_id)?;
        let trimmed = query.trim();
        let embedder = self.embedder_client();
        // The documents of a tender are found here like any other. No draft rests on them.
        let tenders = KnownTenders { documents: BTreeSet::new(), ..self.known_tenders(tender_id, &state)? };
        let (mut passages, used_vector) = if trimmed.is_empty() {
            (Passages::default(), false)
        } else if let Some((client, pid)) = embedder.as_ref() {
            let measured = TelemetryEmbedder::new(client, self, *pid);
            match self.find_passages(Some(&measured as &dyn Embedder), trimmed, &tenders) {
                Ok(passages) => (passages, true),
                Err(_) => (self.find_passages(None, trimmed, &tenders)?, false),
            }
        } else {
            (self.find_passages(None, trimmed, &tenders)?, false)
        };
        let max_score = (if used_vector { 2.0 } else { 1.0 }) / f64::from(RRF_K + 1);
        let today = state.today(self.clock.now());
        let superseded = self.superseded_policy_files(&passages, today)?;
        let judged = judge(&mut passages, &superseded, &self.store.org_policy()?, today);
        let mut hits = Vec::with_capacity(judged.len());
        for Judged { place, passage: chunk, expires_on, age } in judged {
            let scaled = ((place.fused_score / max_score) * 10_000.0).round().clamp(0.0, 10_000.0);
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0.0..=10000.0")]
            let rrf_score_bp = scaled as u16;
            let excerpt_raw: String = chunk.text.chars().take(400).collect();
            let title = strip_path_segments(&chunk.file_name)?;
            let rated = saved_ratings.get(chunk.sha256.as_str()).copied();
            let Warnings { flags, clients: other_clients } =
                passages.checks.get(&chunk.chunk_rowid).map_or_default(|check| check.warnings.clone());
            hits.push(HeritageHitView {
                hit_id: self.ids.next(),
                title,
                excerpt: non_empty(excerpt_raw.trim()).unwrap_or(non_empty("Indexed passage")?),
                ownership: ownership_code(place.ownership),
                doc_date: chunk.doc_date,
                expires_on,
                age,
                is_held: passages.is_held(&chunk),
                is_file_held: passages.checks.get(&chunk.chunk_rowid).is_none_or(|check| check.is_file_held),
                flags,
                other_clients,
                page: chunk.page,
                rrf_score_bp,
                lexical_rank: place.keyword_rank,
                semantic_rank: place.vector_rank,
                content_hash: chunk.sha256.clone(),
                passage_hash: passage_hash(&chunk.text)?,
                ocr_used: chunk.ocr_used,
                ocr_confidence: chunk.ocr_confidence,
                rated_useful: rated.map(|(u, _)| u),
                rated_forgotten: rated.map(|(_, f)| f),
            });
        }
        let engine = if used_vector {
            "bge-m3 (1,024-dim cosine) + SQLite FTS5 RRF"
        } else {
            "SQLite FTS5 RRF (local keyword index; bge-m3 loopback optional)"
        };
        self.record_search_audit(key_id, tender_id, trimmed, "HeritageSearch")?;
        let library = self.library_passages_for(trimmed)?;
        Ok(HeritageSearchView { engine: non_empty(engine)?, query: trimmed.to_owned(), hits, library })
    }

    fn ratings_for_search(
        &self,
        state: &TenderState,
        key_id: KeyId,
        tender_id: WorkpackId,
    ) -> Result<BTreeMap<String, (bool, bool)>, CommandError> {
        let mut ratings = BTreeMap::new();
        for section in owned_sections(state, key_id) {
            let department = crate::analytics::department_str(section.department);
            ratings.extend(self.store.match_ratings_for_department(tender_id, department)?);
        }
        Ok(ratings)
    }

    fn record_search_audit(
        &self,
        key_id: KeyId,
        tender_id: WorkpackId,
        query: &str,
        event_type: &str,
    ) -> Result<(), CommandError> {
        let digest = Sha256Hex::parse(&hex::encode(Sha256::digest(query.as_bytes()))).map_err(|_| INVALID)?;
        self.store.append(kotev_domain::audit::AuditEntry {
            ts: self.clock.now(),
            actor_key_id: key_id,
            event_type: non_empty(event_type)?,
            object_id: Some(tender_id.to_string()),
            payload_hash: digest,
        })?;
        Ok(())
    }

    /// Updates a requirement's status inside the lead's own section, enforcing C-04, C-11 and FR-86.
    pub fn update_requirement_status(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        status: RequirementStatus,
    ) -> Result<SectionWorkspaceView, CommandError> {
        if matches!(status, RequirementStatus::Extracted | RequirementStatus::Assigned) {
            return Err(INVALID);
        }
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let (section, req) = self.answerable(&state, key_id, req_id)?;
        let version = section.versions.last().ok_or(NOT_ALLOWED)?;
        let entry = kotev_domain::event::ManifestEntry { req_id, status, evidence: req.evidence.clone() };
        let manifest = kotev_domain::event::ManifestPublished { version_id: version.version_id, entries: vec![entry] };
        self.execute(tender_id, EventBody::ManifestPublished(manifest))?;
        self.my_section(tender_id, Some(section.section_id))
    }

    /// Attaches evidence by content hash to a requirement in the lead's own section (C-11, C-19, FR-86).
    pub fn attach_evidence(&self, input: AttachEvidenceInput) -> Result<SectionWorkspaceView, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(input.tender_id)?;
        let (section, req) = self.answerable(&state, key_id, input.req_id)?;
        let version = section.versions.last().ok_or(NOT_ALLOWED)?;
        // Until the evidence is written, nobody can hold the file back.
        let turn = self.bid_text.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_file_held(&input.content_hash)? {
            return Err(CommandError::new(ErrorCode::HeldBack));
        }
        let today = state.today(self.clock.now());
        let new_evidence = kotev_domain::tender::EvidenceRef {
            evidence_id: self.ids.next().into(),
            form: input.form,
            content_hash: input.content_hash,
            doc_date: input.doc_date,
            expires_on: input.expires_on,
        };
        let valid_new = !new_evidence.is_expired(today);
        let next_status = if valid_new {
            RequirementStatus::Met
        } else if matches!(req.status, RequirementStatus::Extracted | RequirementStatus::Assigned) {
            RequirementStatus::InProgress
        } else {
            req.status
        };
        let mut evidence = req.evidence.clone();
        evidence.push(new_evidence.clone());
        let entry = kotev_domain::event::ManifestEntry { req_id: input.req_id, status: next_status, evidence };
        let manifest = kotev_domain::event::ManifestPublished { version_id: version.version_id, entries: vec![entry] };
        self.execute(input.tender_id, EventBody::ManifestPublished(manifest))?;
        drop(turn);
        if valid_new {
            for item in state.missing_items.values() {
                if item.req_id == input.req_id && item.status.is_open() {
                    let resolved = MissingItemResolved { item_id: item.item_id, evidence: new_evidence.clone() };
                    self.execute(input.tender_id, EventBody::MissingItemResolved(resolved))?;
                }
            }
        }
        self.my_section(input.tender_id, Some(section.section_id))
    }

    /// Logs a missing item in the Action Bucket for a requirement in the lead's own section (FR-15). It is due on the
    /// client's submission deadline, like every other item (ADR-0073).
    pub fn log_missing_item(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        brief: NonEmptyText,
    ) -> Result<SectionWorkspaceView, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let (section, _) = self.answerable(&state, key_id, req_id)?;
        if !clause_stands(&state, req_id) {
            return Err(REFUSED);
        }
        let item = MissingItemOpened {
            item_id: self.ids.next().into(),
            req_id,
            brief,
            required_format: None,
            standard_ref: None,
            source_hint: None,
            owner_key_id: key_id,
            due_date: None,
        };
        self.execute(tender_id, EventBody::MissingItemOpened(item))?;
        self.my_section(tender_id, Some(section.section_id))
    }

    /// Toggles the lead's own section publish switch (FR-86). Enabling publish ensures a section
    /// version exists in the Work Pack so status and evidence updates can publish manifests.
    pub fn set_section_publishable_view(
        &self,
        tender_id: WorkpackId,
        section_id: SectionId,
        publishable: bool,
    ) -> Result<SectionWorkspaceView, CommandError> {
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let section = owned_section(&state, key_id, section_id)?;
        let was_publishable = self.store.section_publishable(section_id)?;
        self.set_section_publishable(section_id, publishable)?;
        if publishable
            && section.versions.is_empty()
            && let Err(error) = self.publish_version(tender_id, section_id, b"Section published from desktop")
        {
            let _ = self.set_section_publishable(section_id, was_publishable);
            return Err(error.into());
        }
        self.my_section(tender_id, Some(section_id))
    }

    /// A requirement this key may answer: in a section it owns and has switched to publishing.
    pub(crate) fn answerable<'a>(
        &self,
        state: &'a TenderState,
        key_id: KeyId,
        req_id: ReqId,
    ) -> Result<(&'a Section, &'a Requirement), CommandError> {
        let req = visible_requirements(state, key_id)?.into_iter().find(|r| r.req_id == req_id).ok_or(NOT_FOUND)?;
        // One shared with this key's section is visible, and only its own section answers it.
        let section = owned_section(state, key_id, req.section_id).map_err(|_| NOT_ALLOWED)?;
        if !self.store.section_publishable(section.section_id)? {
            return Err(NOT_ALLOWED);
        }
        Ok((section, req))
    }

    /// The tender with this ID among the Work Packs this PC holds; its ID is its Work Pack's.
    /// Of a shredded tender the store keeps only a tombstone, which is how the interface can
    /// say what happened to it.
    pub(crate) fn tender(&self, tender_id: WorkpackId) -> Result<(WorkpackId, TenderState), CommandError> {
        if self.store.shredded(tender_id)?.is_some() {
            return Err(CommandError::new(ErrorCode::Shredded));
        }
        if !self.workpacks()?.contains(&tender_id) {
            return Err(NOT_FOUND);
        }
        let state = self.service.view(tender_id)?.state;
        if state.tender.is_none() {
            return Err(NOT_FOUND);
        }
        live(&state).ok_or(CommandError::new(ErrorCode::Shredded))?;
        Ok((tender_id, state))
    }

    /// The newest tender on this PC that is not shredded.
    fn current_tender(&self) -> Result<Option<TenderState>, CommandError> {
        let mut newest: Option<(UtcMillis, TenderState)> = None;
        for workpack_id in self.workpacks()? {
            let state = self.service.view(workpack_id)?.state;
            let Some(created_at) = live(&state).map(|t| t.created_at) else { continue };
            if newest.as_ref().is_none_or(|(at, _)| created_at > *at) {
                newest = Some((created_at, state));
            }
        }
        Ok(newest.map(|(_, state)| state))
    }

    /// Every key of the directory in force, with its active PC if it has one.
    pub(crate) fn key_holders(&self, state: &TenderState) -> Result<Vec<KeyHolder>, CommandError> {
        let directory = self.org.current()?;
        let mut by_key: BTreeMap<KeyId, &DirectoryEntry> = BTreeMap::new();
        for entry in directory.entries() {
            let held = by_key.entry(entry.key_id).or_insert(entry);
            if entry.status == DeviceStatus::Active {
                *held = entry;
            }
        }
        by_key
            .into_values()
            .map(|entry| {
                let department = owned_department(state, entry.key_id);
                Ok(KeyHolder {
                    key_id: entry.key_id,
                    person: self.display_person(entry.key_id, entry.role, department)?.as_str().to_owned(),
                    role: entry.role,
                    department,
                    // The directory says only whether a PC takes part now, and an inactive one
                    // can be listed again, so "suspended" is as far as it can be read.
                    status: if entry.status == DeviceStatus::Active { KeyStatus::Active } else { KeyStatus::Suspended },
                    device_id: Some(entry.device.device_id),
                    activated_at: None,
                    revoked_at: None,
                })
            })
            .collect()
    }
}

/// Whether the bid still has to answer the requirement. An addendum can replace or withdraw its clause, or it does not
/// apply, and a text for it has no place in the bid.
pub(crate) fn clause_stands(state: &TenderState, req_id: ReqId) -> bool {
    state.requirements.get(&req_id).is_some_and(Requirement::is_asked)
}

/// The round that Final Polish prepares, or the one that stands after a release.
pub(crate) fn polish_round(state: &TenderState) -> u32 {
    let sent_back = state.tender.as_ref().is_some_and(|t| t.status == TenderStatus::Open);
    match (state.round_in_progress, state.approvals.last()) {
        (Some(in_progress), _) => in_progress.round,
        // An owner sent the last round back, so the screen prepares the next one.
        (None, Some(last)) if sent_back => last.round.saturating_add(1),
        (None, last) => last.map_or(1, |approval| approval.round),
    }
}

/// The readiness at one moment: evidence runs out at midnight.
fn readiness_at(state: &TenderState, at: UtcMillis) -> ReadinessView {
    ReadinessView::of(&Rail.compute(state, at), state.rules.release)
}

fn live(state: &TenderState) -> Option<&Tender> {
    state.tender.as_ref().filter(|t| t.status != TenderStatus::Shredded)
}

fn non_empty(text: &str) -> Result<NonEmptyText, CommandError> {
    NonEmptyText::new(text).map_err(|_| INVALID)
}

/// The files of this PC and the offered passages that a suggestion cites.
pub(crate) fn own_files(item: &kotev_store::StoredSuggestion) -> impl Iterator<Item = Uuid7> {
    let own = item.origin == Origin::OwnRecord;
    item.sources.iter().filter(move |_| own).filter_map(|source| source.source_ref.as_str().parse().ok())
}

fn source_ownership(source: &SuggestionSource, whose: &FileOwnership) -> Ownership {
    source.source_ref.as_str().parse().map_or(Ownership::Unknown, |file| whose.of(file))
}

/// Whose documents the sources of some suggestions are.
pub(crate) struct Sources {
    pub whose: FileOwnership,
    /// The suggestions that cannot go into the bid now, with the reason: `names_other_client`, or a source that is held
    /// back since the draft on this PC (`source_held_back`) or for the Bid Manager to decide (`offer_held_back`).
    pub held: BTreeMap<SuggestionId, &'static str>,
}

/// Why a suggestion that passed its checks cannot be accepted. Once the organisation has a name, each source has to be a
/// file that names it. One that changed or left the index since the draft cannot be told from a file of
/// others, so it is no proof either, and taking the names back does not make it one.
fn no_proof(item: &kotev_store::StoredSuggestion, sources: &Sources) -> Option<&'static str> {
    let Sources { whose, held } = sources;
    let held = held.get(&item.suggestion_id).copied();
    if item.origin != Origin::OwnRecord || held == Some("names_other_client") {
        return held;
    }
    if item.sources.iter().any(|source| source_ownership(source, whose) == Ownership::NotOurs) {
        return Some("source_not_ours");
    }
    let is_there = |source: &SuggestionSource| source.source_ref.as_str().parse().is_ok_and(|id| whose.may_prove(id));
    // The Authority does not get a passage that the Bid Manager's PC holds back, so it is not there either.
    held.or_else(|| (!item.sources.iter().all(is_there)).then_some("source_gone"))
}

fn build_suggestion_view(
    state: &TenderState,
    item: kotev_store::StoredSuggestion,
    decided: Option<SuggestionDecidedView>,
    lead: LeadInputView,
    released: bool,
    sources: &Sources,
    offering: &BTreeMap<KeyId, NonEmptyText>,
) -> Result<Option<SuggestionView>, CommandError> {
    let Some(req) = state.requirements.get(&item.req_id) else { return Ok(None) };
    let Some(sec) = state.sections.get(&req.section_id) else { return Ok(None) };
    let all_ok = item.checks.all_passed();
    let has_source = !item.sources.is_empty();
    let no_proof = no_proof(&item, sources);
    let view_state = match item.decision {
        _ if !req.is_asked() => "clause_replaced",
        _ if state.found_wrong(item.req_id, &item.text) => "found_wrong",
        SuggestionDecision::Accepted if released => "released",
        SuggestionDecision::Accepted => "accepted",
        SuggestionDecision::Rejected => "rejected",
        SuggestionDecision::Proposed if all_ok && has_source => no_proof.unwrap_or("passed_checks"),
        SuggestionDecision::Proposed => "failed_checks",
    };
    let held = sources.held.get(&item.suggestion_id).copied();
    let lost_proof = held.or(no_proof).filter(|_| view_state == "accepted");
    let refusal_reason = if !has_source {
        Some(non_empty("Blocked by rule C-09: suggestion cites no verified source")?)
    } else if !all_ok {
        Some(non_empty("Failed one or more Final Polish verification checks (FR-34, FR-92)")?)
    } else {
        None
    };
    let sources = item
        .sources
        .into_iter()
        .map(|src| -> Result<SuggestionSourceView, CommandError> {
            let clean_ref = strip_path_segments(src.source_ref.as_str())?;
            Ok(SuggestionSourceView {
                ownership: (item.origin == Origin::OwnRecord)
                    .then(|| ownership_code(source_ownership(&src, &sources.whose))),
                title: src.title.unwrap_or_else(|| clean_ref.clone()),
                source_ref: clean_ref,
                doc_id: None,
                page: src.page,
                doc_date: src.doc_date,
                stale: src.stale,
                passage: src.passage,
                offered_by: src.offered_by.and_then(|key| offering.get(&key).cloned()),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let external_meta = (item.origin == Origin::External)
        .then(|| -> Result<ExternalMetaView, CommandError> {
            let mode_b_source = sources
                .iter()
                .find_map(|s| s.source_ref.as_str().strip_prefix("External · "))
                .filter(|rest| rest.starts_with("Online draft (Mode B)"));
            let source = non_empty(mode_b_source.unwrap_or("Reference Library"))?;
            Ok(ExternalMetaView { source, jurisdiction: None, effective_date: None })
        })
        .transpose()?;
    Ok(Some(SuggestionView {
        suggestion_id: item.suggestion_id,
        req_id: item.req_id,
        clause_ref: req.clause_ref.clone(),
        doc_id: req.doc_id,
        page: req.page,
        department: sec.department,
        round: item.round,
        anchor: item.anchor,
        original_excerpt: req.quote.clone(),
        text: item.text,
        origin: item.origin,
        external_meta,
        sources,
        checks: Some(SuggestionChecksView {
            freshness: item.checks.freshness,
            confidentiality: item.checks.confidentiality,
            consistency: item.checks.consistency,
            coverage: item.checks.coverage,
        }),
        state: view_state,
        decided,
        lost_proof,
        refusal_reason,
        lead,
    }))
}

fn build_benchmark_runs(
    persisted_runs: Vec<kotev_store::StoredEvalRun>,
) -> Result<Vec<BenchmarkRunView>, CommandError> {
    if persisted_runs.is_empty() {
        let measured_on: PlainDate = "2026-12-19".parse().map_err(|_| INVALID)?;
        return Ok(vec![BenchmarkRunView {
            fixture_id: non_empty("t01-t03 synthetic golden suite")?,
            dataset_kind: "synthetic",
            mode: non_empty("Qwen3-8B Q4_K_M (CPU)")?,
            requirements_scored: 108,
            confident_wrong_met: 0,
            decoy_passed: 23,
            decoy_total: 23,
            median_tok_s_hundredths: Some(543),
            peak_rss_mib: Some(9070),
            brier_bp: None,
            ece_bp: None,
            macro_f1_bp: None,
            measured_on,
        }]);
    }
    persisted_runs
        .into_iter()
        .map(|r| -> Result<BenchmarkRunView, CommandError> {
            Ok(BenchmarkRunView {
                fixture_id: non_empty(&r.fixture_id)?,
                dataset_kind: if r.dataset_kind == "pilot" { "pilot" } else { "synthetic" },
                mode: non_empty(&r.mode)?,
                requirements_scored: r.requirements_scored,
                confident_wrong_met: r.confident_wrong_met,
                decoy_passed: r.decoy_passed,
                decoy_total: r.decoy_total,
                median_tok_s_hundredths: r.median_tok_s_hundredths,
                peak_rss_mib: r.peak_rss_mib,
                brier_bp: r.brier_bp,
                ece_bp: r.ece_bp,
                macro_f1_bp: r.macro_f1_bp,
                measured_on: r.measured_on,
            })
        })
        .collect()
}

fn build_model_inventory(ai_telemetry: &[AiModelTelemetryView]) -> Result<Vec<ModelInventoryView>, CommandError> {
    MANIFEST
        .iter()
        .map(|entry| -> Result<ModelInventoryView, CommandError> {
            let role_label = match entry.role {
                ModelRole::Generation(Tier::Ram8Gb) => "Local generation (8 GB tier)",
                ModelRole::Generation(Tier::Ram16Gb) => "Local generation (16 GB tier)",
                ModelRole::Generation(Tier::Ram32Gb) => "Local generation (32 GB tier)",
                ModelRole::Embedding => "Local semantic embeddings (1,024-dim cosine)",
            };
            let live_tok_s = ai_telemetry
                .iter()
                .find(|t| t.model_name.as_str() == entry.file_name)
                .and_then(|t| t.median_tok_s_hundredths);
            let (pin_state, sha256_prefix, size_mb, status_note) = match entry.pin {
                Pin::Sha256 { hex, size_bytes } => {
                    let mb = u32::try_from((size_bytes + 500_000) / 1_000_000).ok();
                    let prefix = hex.get(..12).map(non_empty).transpose()?;
                    let note = if let Some(hundredths) = live_tok_s {
                        format!(
                            "Pinned SHA-256 verified ({}.{:02} tok/s median observed on this PC)",
                            hundredths / 100,
                            hundredths % 100
                        )
                    } else if entry.role == ModelRole::Embedding {
                        "Pinned SHA-256 verified (ADR-0057, 100+ languages)".to_owned()
                    } else if entry.role == ModelRole::Generation(Tier::Ram16Gb) {
                        "Pinned SHA-256 verified on reference CPU suite (5.43 tok/s median)".to_owned()
                    } else {
                        "Pinned SHA-256 verified (unmeasured on this PC)".to_owned()
                    };
                    ("pinned", prefix, mb, note)
                }
                Pin::Unset => {
                    ("unpinned", None, None, "Unpinned: refused until reviewed GGUF hash is recorded".to_owned())
                }
            };
            Ok(ModelInventoryView {
                name: non_empty(entry.file_name)?,
                role: non_empty(role_label)?,
                licence: non_empty(entry.licence)?,
                pin_state,
                sha256_prefix,
                size_mb,
                status_note: non_empty(&status_note)?,
            })
        })
        .collect()
}

pub(crate) fn parse_department_name(value: &str) -> Option<Department> {
    match value {
        "qa_qc" => Some(Department::QaQc),
        "hse" => Some(Department::Hse),
        "finance" => Some(Department::Finance),
        "core_technical" => Some(Department::CoreTechnical),
        "legal_hr_national_content" => Some(Department::LegalHrNationalContent),
        _ => None,
    }
}

/// The department a lead is described by when no name is known: the first they own.
fn owned_department(state: &TenderState, key_id: KeyId) -> Option<Department> {
    owned_sections(state, key_id).next().map(|s| s.department)
}

impl App {
    pub(crate) fn display_person(
        &self,
        key_id: KeyId,
        role: Role,
        department: Option<Department>,
    ) -> Result<NonEmptyText, CommandError> {
        if let Some(name) = self.named_person(key_id)
            && let Ok(text) = NonEmptyText::new(&name)
        {
            return Ok(text);
        }
        person(role, department)
    }

    fn authority_display(&self) -> Result<NonEmptyText, CommandError> {
        let current = self.org.current().map_err(CommandError::from)?;
        let Some(entry) = current
            .entries()
            .iter()
            .find(|entry| entry.role == Role::Authority && entry.status == DeviceStatus::Active)
        else {
            return person(Role::Authority, None);
        };
        self.display_person(entry.key_id, Role::Authority, None)
    }
}

/// The signed device directory carries no names. A saved key-ring name is used when it differs
/// from the seeded role and key id. Otherwise the holder is shown by role and department.
pub(crate) fn person(role: Role, department: Option<Department>) -> Result<NonEmptyText, CommandError> {
    let label = match (role, department) {
        (Role::Authority, _) => "Authority",
        (Role::BidManager, _) => "Bid Manager",
        (Role::DepartmentLead, Some(Department::QaQc)) => "QA and QC lead",
        (Role::DepartmentLead, Some(Department::Hse)) => "HSE lead",
        (Role::DepartmentLead, Some(Department::Finance)) => "Finance lead",
        (Role::DepartmentLead, Some(Department::CoreTechnical)) => "Core technical lead",
        (Role::DepartmentLead, Some(Department::LegalHrNationalContent)) => "Legal, HR and national content lead",
        (Role::DepartmentLead, None) => "Department lead",
    };
    NonEmptyText::new(label).map_err(|_| CommandError::new(ErrorCode::Invalid))
}

fn section_requirements(state: &TenderState, section_id: SectionId) -> Vec<Requirement> {
    state.requirements.values().filter(|r| belongs_to(r, section_id)).cloned().collect()
}

fn cited_documents(state: &TenderState, requirements: &[Requirement]) -> Result<Vec<TenderDocument>, CommandError> {
    let cited: BTreeSet<DocId> = requirements.iter().map(|r| r.doc_id).collect();
    cited.iter().filter_map(|id| state.documents.get(id)).map(display_only).collect()
}

pub(crate) fn strip_path_segments(raw: &str) -> Result<NonEmptyText, CommandError> {
    raw.rsplit(['/', '\\']).find_map(|part| NonEmptyText::new(part).ok()).ok_or(CommandError::new(ErrorCode::Corrupt))
}

/// A document as the interface may see it: its name without any folder. A peer's event is
/// untrusted, and the domain does not refuse a name with a path in it.
fn display_only(document: &TenderDocument) -> Result<TenderDocument, CommandError> {
    let file_name = strip_path_segments(document.file_name.as_str())?;
    Ok(TenderDocument { file_name, ..document.clone() })
}

#[cfg(test)]
mod tests {
    use kotev_app::AppError;
    use kotev_app::ports::{PortError, PortErrorKind};
    use kotev_crypto::directory;
    use kotev_domain::fold::Reports;
    use kotev_domain::ids::EventId;
    use kotev_domain::tender::{DocKind, ReadabilityReport};
    use kotev_sync::PullReport;
    use kotev_sync::hosted::CLOCK_OFF;
    use kotev_testkit::fixtures::{id, sha, text, ts};

    use super::*;

    #[test]
    fn adr_0049_a_pass_keeps_both_alerts_what_was_left_unchecked_and_each_failure() {
        let at = ts("2027-02-02T09:00:00Z");
        let unchecked = (1..=2).map(|n| EventId::from_bytes([n; 32])).collect();
        let pulled = PullReport {
            reports: Reports { succession_unchecked: unchecked, ..Reports::default() },
            ..PullReport::default()
        };
        let eleven_minutes_ahead = Some(11 * 60_000);
        let report = SyncReport {
            pulled: BTreeMap::from([(WorkpackId::from_bytes([1; 32]), pulled)]),
            clock_offset_ms: eleven_minutes_ahead,
            ..SyncReport::default()
        };
        let pass = PassView::of(at, &Ok(report), &Ok(()));
        assert_eq!((pass.at, pass.n_17, pass.n_19, pass.succession_unchecked, pass.failure), (at, true, true, 2, None));
        assert!(!PassView::of(at, &Ok(SyncReport::default()), &Ok(())).n_17);

        let refused_name = kotev_app::ports::ObjectName::directory(4);
        let refused = PullReport {
            refused: vec![(refused_name.clone(), PortError::new(PortErrorKind::Denied, "directory refused"))],
            ..PullReport::default()
        };
        let named = PassView::of(
            at,
            &Ok(SyncReport {
                pulled: BTreeMap::from([(WorkpackId::from_bytes([2; 32]), refused)]),
                ..SyncReport::default()
            }),
            &Ok(()),
        );
        assert_eq!(named.n_17_objects, vec![refused_name.as_str().to_owned()]);
        assert_eq!((named.n_17, named.from_a_newer_app), (true, 0));

        let (sync_failed, due_check_failed) =
            (CommandError::new(ErrorCode::NotEnrolled), CommandError::new(ErrorCode::Unavailable));
        let both = PassView::of(at, &Err(sync_failed), &Err::<(), _>(due_check_failed));
        assert_eq!((both.failure, both.reminders_failure), (Some(sync_failed), Some(due_check_failed)));
        for (offline, sync_end) in [(false, SyncEnd::Finished), (true, SyncEnd::OutOfReach)] {
            let report = Ok(SyncReport { offline, ..SyncReport::default() });
            let pass = PassView::of(at, &report, &Err::<(), _>(due_check_failed));
            assert_eq!((pass.sync_end, pass.failure, pass.reminders_failure), (sync_end, None, Some(due_check_failed)));
        }
    }

    #[test]
    fn n_17_a_place_that_is_out_of_reach_is_told_apart_from_something_left_out() {
        let end = |report: SyncReport| {
            let pass = PassView::of(ts("2027-02-02T09:00:00Z"), &Ok(report), &Ok(()));
            (pass.sync_end, pass.n_17, pass.left_out)
        };
        let away = || SyncReport { offline: true, ..SyncReport::default() };
        let one = WorkpackId::from_bytes([1; 32]);
        let failed = |error| BTreeMap::from([(one, AppError::Port(error))]);
        let waits = |error| {
            let waiting = vec![(kotev_app::ports::ObjectName::directory(4), error)];
            SyncReport {
                pulled: BTreeMap::from([(one, PullReport { waiting, ..PullReport::default() })]),
                ..SyncReport::default()
            }
        };
        let no_access = kotev_sync::folder::NO_ACCESS;
        assert_eq!(end(SyncReport::default()), (SyncEnd::Finished, false, false));
        assert_eq!(end(away()), (SyncEnd::OutOfReach, false, false));
        assert_eq!(
            end(SyncReport { unreachable_for_over_an_hour: true, ..away() }),
            (SyncEnd::OutOfReach, true, false)
        );
        assert_eq!(end(SyncReport { failed: failed(no_access), ..away() }), (SyncEnd::Stopped, true, true));
        assert_eq!(end(SyncReport { failed: failed(CLOCK_OFF), ..away() }), (SyncEnd::Stopped, false, false));
        assert_eq!(end(waits(CLOCK_OFF)), (SyncEnd::Stopped, false, false), "refused in the middle of a pull");
        assert_eq!(end(waits(kotev_sync::folder::FOLDER_UNAVAILABLE)), (SyncEnd::OutOfReach, false, false));
        assert_eq!(
            end(waits(PortError::new(PortErrorKind::NotFound, "on its way"))),
            (SyncEnd::Finished, false, false)
        );
        assert!(waits(CLOCK_OFF).raises_n_19() && !waits(no_access).raises_n_19());
        let pushed = kotev_sync::PushReport { stopped: Some(no_access), ..kotev_sync::PushReport::default() };
        let cannot_send = SyncReport { pushed, unreachable_for_over_an_hour: true, ..SyncReport::default() };
        assert_eq!(end(cannot_send), (SyncEnd::Stopped, true, false), "the place can be reached");
    }

    #[test]
    fn adr_0096_an_event_of_a_newer_version_asks_for_an_update_and_raises_no_alarm() {
        let event = kotev_app::ports::ObjectName::event(EventId::from_bytes([3; 32]));
        let pass = |refused| {
            let from_a_newer_app = BTreeMap::from([(event.clone(), id(1))]);
            let pulled = PullReport { refused, from_a_newer_app, ..PullReport::default() };
            let report = SyncReport {
                pulled: BTreeMap::from([(WorkpackId::from_bytes([1; 32]), pulled)]),
                ..SyncReport::default()
            };
            let pass = PassView::of(ts("2027-02-02T09:00:00Z"), &Ok(report), &Ok(()));
            (pass.n_17, pass.n_17_objects, pass.from_a_newer_app)
        };
        assert_eq!(pass(vec![]), (false, vec![], 1));
        let forged = kotev_app::ports::ObjectName::directory(4);
        assert_eq!(
            pass(vec![(forged.clone(), directory::UNKNOWN_VERSION)]),
            (true, vec![forged.as_str().to_owned()], 1)
        );
    }

    fn named(name: &str) -> TenderDocument {
        TenderDocument {
            doc_id: id(1),
            file_name: text(name),
            sha256: sha(1),
            pages: Some(2),
            kind: DocKind::Main,
            readability: ReadabilityReport::default(),
            received_at: ts("2027-02-01T09:00:00Z"),
        }
    }

    #[test]
    fn c_19_a_document_reaches_the_interface_without_its_folder() {
        for name in ["C:\\Users\\bm\\Bids\\ITT.pdf", "/home/bm/bids/ITT.pdf", "Bids/ITT.pdf/", "ITT.pdf"] {
            assert_eq!(display_only(&named(name)).unwrap().file_name, text("ITT.pdf"), "{name}");
        }
        assert_eq!(display_only(&named("/ \\ /")).unwrap_err().code, ErrorCode::Corrupt);
    }
}
