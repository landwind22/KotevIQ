//! Field operations, governance, intake, Q&A interrogation, security ceremonies,
//! audit export, local heritage folder indexing, app lock, and Success Log views.

use std::fs;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::PoisonError;
use std::time::Duration;

use kotev_app::ports::{DocumentParser, ParsedDocument, ParsedPage};
use kotev_domain::event::{CriticalFlagSet, DeadlineChanged, DeadlineConfirmed, EventBody, RequirementOverridden};
use kotev_domain::ids::{DocId, ReqId, WorkpackId};
use kotev_domain::learning::LossReason;
use kotev_domain::tender::{DocKind, NonEmptyText, ReadabilityReport, RequirementStatus, Sha256Hex};
use kotev_domain::time::{Deadline, TzName, UtcMillis};
use kotev_sectionalizer::AnswerStatus;
use kotev_store::{FolderRuleKind, InAppAlert, TenderOutcome};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

use crate::alert_detail::{AlertDetail, new_in_app_alert};
use crate::analytics::TelemetryGenerator;
use crate::app::App;
use crate::app_lock::AppLockStatus;
use crate::disk_encryption::DiskEncryptionStatus;
use crate::error::{CommandError, ErrorCode};
use crate::indexer::IndexSummary;
use crate::retention::RetentionView;

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const FILE_NOT_OPENED: CommandError = CommandError::new(ErrorCode::FileNotOpened);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeritageScopeView {
    pub scope_id: String,
    pub display_name: String,
    pub rule: &'static str,
    pub updated_at: UtcMillis,
}

/// The folders that this PC searches or leaves out, and the files in them that have a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeritageFoldersView {
    pub scopes: Vec<HeritageScopeView>,
    pub locked_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InAppAlertView {
    pub code: String,
    pub detail: AlertDetail,
    pub created_at: UtcMillis,
}

impl InAppAlertView {
    pub(crate) fn from_stored(alert: InAppAlert) -> Result<Self, CommandError> {
        let detail = AlertDetail::from_stored(alert.detail_json.as_deref(), alert.summary)?;
        Ok(Self { code: alert.code, detail, created_at: alert.created_at })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuccessLogView {
    pub tender_id: WorkpackId,
    pub title: String,
    pub outcome: &'static str,
    pub score_bps: Option<u16>,
    pub debrief: String,
    pub pack_loaded_at: Option<UtcMillis>,
    pub first_draft_at: Option<UtcMillis>,
    pub go_reached_at: Option<UtcMillis>,
    pub approved_at: Option<UtcMillis>,
    pub submitted_at: Option<UtcMillis>,
    pub baseline_hours: u32,
    pub actual_hours: u32,
    pub hours_saved: u32,
    pub hours_delta: i32,
    pub recorded_at: UtcMillis,
    pub buyer: Option<String>,
    pub jurisdiction: Option<String>,
    pub contract_value_band: Option<String>,
    pub currency: Option<String>,
    pub loss_reason_code: Option<String>,
    pub addendum_count: u32,
    pub deadline_revision_count: u32,
    pub override_count: u32,
    pub gate_blocks_at_submit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OperationsOverviewView {
    pub tender_id: WorkpackId,
    pub tender_title: String,
    pub critical: bool,
    pub deadline_confirmed: bool,
    pub disk_encryption: DiskEncryptionStatus,
    pub app_lock: AppLockStatus,
    pub audit_chain_valid: bool,
    pub audit_records_verified: u64,
    pub external_send_count: u64,
    pub in_app_alerts: Vec<InAppAlertView>,
    pub success_log: Vec<SuccessLogView>,
    pub retention: RetentionView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InterrogationAnswerView {
    pub status: &'static str,
    pub req_id: Option<ReqId>,
    pub clause_ref: Option<String>,
    pub page: Option<u32>,
    pub evidence_count: u32,
    pub confidence: &'static str,
    pub needs_review: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IngestResultView {
    pub doc_id: DocId,
    pub file_name: String,
    pub requirements_added: u32,
    pub superseded_count: u32,
    pub pages_unreadable: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndexSummaryView {
    pub files_scanned: u32,
    pub files_indexed: u32,
    pub files_skipped_unchanged: u32,
    pub files_skipped_private: u32,
    pub files_locked: u32,
    pub files_failed: u32,
    pub chunks_written: u32,
}

impl From<IndexSummary> for IndexSummaryView {
    fn from(s: IndexSummary) -> Self {
        Self {
            files_scanned: s.files_scanned,
            files_indexed: s.files_indexed,
            files_skipped_unchanged: s.files_skipped_unchanged,
            files_skipped_private: s.files_skipped_private,
            files_locked: s.files_locked,
            files_failed: s.files_failed,
            chunks_written: s.chunks_written,
        }
    }
}

impl App {
    /// Returns the consolidated Operations, Governance & Security overview for the active tender.
    pub fn operations_overview(&self, tender_id: WorkpackId) -> Result<OperationsOverviewView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let state = self.service.view(tender_id)?.state;
        let tender = state.tender.as_ref().ok_or_else(|| CommandError::new(ErrorCode::NotFound))?;
        let in_app_alerts = self
            .alerts_that_hold(tender_id, &state)?
            .into_iter()
            .map(InAppAlertView::from_stored)
            .collect::<Result<Vec<_>, _>>()?;
        let success_log = self
            .store
            .success_logs()?
            .into_iter()
            .map(|s| {
                let hours_delta = i32::try_from(i64::from(s.baseline_hours) - i64::from(s.actual_hours))
                    .unwrap_or(if s.baseline_hours >= s.actual_hours { i32::MAX } else { i32::MIN });
                SuccessLogView {
                    tender_id: s.tender_id,
                    title: s.title,
                    outcome: s.outcome.as_str(),
                    score_bps: s.score_bps,
                    debrief: s.debrief,
                    pack_loaded_at: s.pack_loaded_at,
                    first_draft_at: s.first_draft_at,
                    go_reached_at: s.go_reached_at,
                    approved_at: s.approved_at,
                    submitted_at: s.submitted_at,
                    baseline_hours: s.baseline_hours,
                    actual_hours: s.actual_hours,
                    hours_saved: s.baseline_hours.saturating_sub(s.actual_hours),
                    hours_delta,
                    recorded_at: s.recorded_at,
                    buyer: s.buyer,
                    jurisdiction: s.jurisdiction,
                    contract_value_band: s.contract_value_band,
                    currency: s.currency,
                    loss_reason_code: s.loss_reason_code,
                    addendum_count: s.addendum_count,
                    deadline_revision_count: s.deadline_revision_count,
                    override_count: s.override_count,
                    gate_blocks_at_submit: s.gate_blocks_at_submit,
                }
            })
            .collect();
        let audit_check = self.store.verify_audit_chain_incremental(self.clock.now());
        let (audit_chain_valid, audit_records_verified) = match audit_check {
            Ok(v) => (true, v.total_records),
            Err(_) => (false, 0),
        };
        Ok(OperationsOverviewView {
            tender_id,
            tender_title: tender.title.as_str().to_owned(),
            critical: tender.critical,
            deadline_confirmed: tender.confirmed.is_some(),
            disk_encryption: self.disk_encryption_status(),
            app_lock: self.app_lock_status()?,
            audit_chain_valid,
            audit_records_verified,
            external_send_count: self.store.external_send_count()?,
            in_app_alerts,
            success_log,
            retention: self.retention_view(tender_id, &state)?,
        })
    }

    /// Confirms or updates the tender's submission deadline (C-06, C-18, E-02, N-02).
    pub fn confirm_or_change_deadline(
        &self,
        tender_id: WorkpackId,
        deadline_ms: i64,
        tz: &str,
        submission_method: &str,
    ) -> Result<OperationsOverviewView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let at = UtcMillis::new(deadline_ms).map_err(|_| INVALID)?;
        let zone = TzName::parse(tz).map_err(|_| INVALID)?;
        let deadline = Deadline { at, tz: zone };
        self.actor_after_first_pull(tender_id)?;
        let state = self.service.view(tender_id)?.state;
        let tender = state.tender.as_ref().ok_or_else(|| CommandError::new(ErrorCode::NotFound))?;
        let was_confirmed = tender.confirmed.is_some();
        let tender_title = tender.title.as_str().to_owned();
        if was_confirmed {
            let change_id = self.ids.next().into();
            self.execute(
                tender_id,
                EventBody::DeadlineChanged(DeadlineChanged { change_id, deadline, source_doc_id: None }),
            )?;
        } else {
            let method = NonEmptyText::new(submission_method).map_err(|_| INVALID)?;
            self.start_with_the_last_rules(tender_id)?;
            self.execute(
                tender_id,
                EventBody::DeadlineConfirmed(DeadlineConfirmed { deadline, submission_method: method }),
            )?;
        }
        let now = self.clock.now();
        let detail = if was_confirmed {
            AlertDetail::DeadlineUpdated { tender_title }
        } else {
            AlertDetail::DeadlineConfirmed { tender_title }
        };
        let alert = new_in_app_alert(
            self.ids.next(),
            Some(tender_id),
            "N-02",
            None,
            &detail,
            now,
            format!("N-02/{tender_id}/{deadline_ms}"),
        )?;
        let _ = self.store.record_in_app_alert(&alert);
        self.operations_overview(tender_id)
    }

    /// Answers a free-text question over the active tender without fabricating status (FR-97, UC-14).
    pub fn interrogate_tender_view(
        &self,
        tender_id: WorkpackId,
        question: &str,
    ) -> Result<InterrogationAnswerView, CommandError> {
        let trimmed = question.trim();
        if trimmed.is_empty() {
            return Err(INVALID);
        }
        let ans = self.interrogate_tender(tender_id, trimmed)?;
        let status = match ans.status {
            AnswerStatus::Met => "met",
            AnswerStatus::PartlyMet => "partly_met",
            AnswerStatus::NotMet => "not_met",
            AnswerStatus::NotFound => "not_found",
        };
        let confidence = match ans.confidence {
            kotev_domain::tender::Confidence::High => "high",
            kotev_domain::tender::Confidence::Medium => "medium",
            kotev_domain::tender::Confidence::Low => "low",
        };
        Ok(InterrogationAnswerView {
            status,
            req_id: ans.req_id,
            clause_ref: ans.source.as_ref().and_then(|s| s.clause_ref.clone()),
            page: ans.source.as_ref().map(|s| s.page.get()),
            evidence_count: u32::try_from(ans.evidence.len()).unwrap_or(u32::MAX),
            confidence,
            needs_review: ans.needs_review(),
        })
    }

    /// Exports the signed, hash-chained local audit log as UTF-8 JSON (C-14, FR-73).
    pub fn export_audit_log_json(&self) -> Result<String, CommandError> {
        let bytes = self.export_audit_log().map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
        String::from_utf8(bytes).map_err(|_| CommandError::new(ErrorCode::Unavailable))
    }

    /// The folders of past bids on this PC. Every key holder chooses their own, so a lead reads them too (FR-10, UC-03).
    pub fn heritage_folders_view(&self) -> Result<HeritageFoldersView, CommandError> {
        self.actor()?;
        Ok(HeritageFoldersView {
            scopes: self.store.heritage_folders()?.iter().map(heritage_scope_view).collect(),
            locked_files: self.store.locked_file_names()?,
        })
    }

    /// Adds or updates a local Heritage folder rule and returns safe display scopes (FR-10, C-19, UC-03).
    pub fn save_heritage_folder_view(
        &self,
        folder_path: &str,
        allow: bool,
    ) -> Result<Vec<HeritageScopeView>, CommandError> {
        let trimmed = folder_path.trim();
        if trimmed.is_empty() {
            return Err(INVALID);
        }
        let canonical = std::fs::canonicalize(trimmed)
            .ok()
            .and_then(|p| p.to_str().map(str::to_owned))
            .unwrap_or_else(|| trimmed.to_owned());
        let scope_id = self.ids.next().to_string();
        let rule = if allow { FolderRuleKind::Allow } else { FolderRuleKind::Exclude };
        self.store.save_heritage_folder_with_id(Some(&scope_id), &canonical, rule, self.clock.now())?;
        self.apply_heritage_rules()?;
        Ok(self.store.heritage_folders()?.iter().map(heritage_scope_view).collect())
    }

    /// Takes a folder off the list of past bids, and its files out of the index unless another rule still allows
    /// them. The files themselves stay (FR-10). A folder that was left out can be read from then on, so
    /// `search_again` asks the person outside the web view, which can widen the search in no way (C-19). The list
    /// stays as it is when the answer is no, and when the rule changed in the meantime.
    pub fn remove_heritage_folder_view(
        &self,
        scope_id: &str,
        search_again: impl FnOnce(&str) -> Result<bool, CommandError>,
    ) -> Result<Vec<HeritageScopeView>, CommandError> {
        let rule = self.store.heritage_folders()?.into_iter().find(|rule| scope_id_of(rule) == scope_id);
        let rule = rule.ok_or(CommandError::new(ErrorCode::NotFound))?;
        if rule.rule == FolderRuleKind::Allow || search_again(&rule.folder_path)? {
            self.store.remove_heritage_folder(&rule.folder_path, rule.rule)?;
            self.apply_heritage_rules()?;
        }
        Ok(self.store.heritage_folders()?.iter().map(heritage_scope_view).collect())
    }

    /// Runs incremental read-only Heritage indexing over configured folders (FR-11, UC-03, N-15).
    pub fn run_heritage_index_view(&self) -> Result<IndexSummaryView, CommandError> {
        Ok(self.index_heritage_folders()?.into())
    }

    /// Records the Authority's logged override reason on a requirement (C-04, C-10).
    pub fn override_requirement_view(
        &self,
        tender_id: WorkpackId,
        req_id: ReqId,
        status: RequirementStatus,
        reason: NonEmptyText,
    ) -> Result<OperationsOverviewView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        self.execute(tender_id, EventBody::RequirementOverridden(RequirementOverridden { req_id, status, reason }))?;
        self.operations_overview(tender_id)
    }

    /// Toggles the tender's critical flag for full-window SMS reminders (FR-90).
    pub fn toggle_critical_flag_view(
        &self,
        tender_id: WorkpackId,
        critical: bool,
    ) -> Result<OperationsOverviewView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        self.execute(tender_id, EventBody::CriticalFlagSet(CriticalFlagSet { critical }))?;
        self.operations_overview(tender_id)
    }

    /// Records the final tender outcome and archives the Success Log entry (FR-50, FR-98, UC-15, E-05).
    pub fn record_outcome_view(
        &self,
        tender_id: WorkpackId,
        outcome: &str,
        debrief: &str,
        baseline_hours: u32,
        actual_hours: u32,
    ) -> Result<OperationsOverviewView, CommandError> {
        self.record_outcome_detailed_view(tender_id, outcome, debrief, baseline_hours, actual_hours, None, None, None)
    }

    /// Records the final tender outcome with optional structured EPC win/loss metadata.
    #[expect(clippy::too_many_arguments, reason = "optional structured EPC win/loss attributes")]
    pub fn record_outcome_detailed_view(
        &self,
        tender_id: WorkpackId,
        outcome: &str,
        debrief: &str,
        baseline_hours: u32,
        actual_hours: u32,
        contract_value_band: Option<&str>,
        currency: Option<&str>,
        lost_because: Option<LossReason>,
    ) -> Result<OperationsOverviewView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let parsed = TenderOutcome::parse(outcome).map_err(|_| INVALID)?;
        let opt_trim = |v: Option<&str>| v.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        self.record_outcome_and_archive_detailed(
            tender_id,
            parsed,
            debrief.trim().to_owned(),
            baseline_hours,
            actual_hours,
            opt_trim(contract_value_band),
            opt_trim(currency),
            lost_because,
        )?;
        self.operations_overview(tender_id)
    }

    /// Ingests plain text or Markdown of a tender document or addendum and extracts requirements (FR-01, FR-02, FR-06, E-03).
    pub fn ingest_document_text_view(
        &self,
        tender_id: WorkpackId,
        file_name: &str,
        amends: Option<DocId>,
        text: &str,
    ) -> Result<IngestResultView, CommandError> {
        let clean_name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name).trim();
        let name = NonEmptyText::new(clean_name).map_err(|_| INVALID)?;
        if text.trim().is_empty() {
            return Err(INVALID);
        }
        let sha256 = Sha256Hex::parse(&hex::encode(Sha256::digest(text.as_bytes()))).map_err(|_| INVALID)?;
        let pages: Vec<ParsedPage> = text
            .split('\u{c}')
            .enumerate()
            .filter_map(|(i, p)| {
                let num = NonZeroU32::new(u32::try_from(i + 1).ok()?)?;
                Some(ParsedPage {
                    number: num,
                    text: p.to_owned(),
                    heading_path: Vec::new(),
                    ocr_used: false,
                    ocr_confidence: None,
                    page_kind: kotev_app::ports::PageKind::Native,
                    blocks: Vec::new(),
                })
            })
            .collect();
        let parsed = ParsedDocument { sha256, pages, margins: String::new(), ocr_provenance: None };
        self.finish_ingest(tender_id, &name, amends, &parsed, ReadabilityReport::default(), None)
    }

    /// Reads a tender file in Rust, hashes the original bytes, and extracts requirements (FR-01, FR-02, C-19).
    /// The reply carries the display name only. The path never leaves this function. An addendum names in `amends`
    /// the main document that it changes.
    pub fn ingest_tender_file_view(
        &self,
        tender_id: WorkpackId,
        path: &Path,
        amends: Option<DocId>,
    ) -> Result<IngestResultView, CommandError> {
        if !self.actor()?.runs_the_bid() {
            return Err(NOT_ALLOWED);
        }
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .ok_or(INVALID)?;
        let name = NonEmptyText::new(file_name).map_err(|_| INVALID)?;
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(CommandError::new(ErrorCode::NotFound));
            }
            Err(_) => return Err(FILE_NOT_OPENED),
        };
        if bytes.is_empty() {
            return Err(INVALID);
        }
        let sha256 = Sha256Hex::parse(&hex::encode(Sha256::digest(&bytes))).map_err(|_| INVALID)?;
        let _turn = self.intake.lock().unwrap_or_else(PoisonError::into_inner);
        // The first write after a start pulls the Work Pack. It comes before the checks, or they judge an old state.
        self.actor_after_first_pull(tender_id)?;
        // The tender rules refuse the first two as well, but only after a long PDF was read for minutes.
        let state = self.service.view(tender_id)?.state;
        state.check_before_submission()?;
        if state.documents.values().any(|document| document.sha256 == sha256) {
            return Err(CommandError::new(ErrorCode::AlreadyAdded));
        }
        if amends.is_some_and(|id| !state.documents.get(&id).is_some_and(|document| document.kind == DocKind::Main)) {
            return Err(CommandError::new(ErrorCode::NotFound));
        }
        let (parsed, readability) = self.parse_tender_file(path, &bytes, sha256.clone())?;
        let again = fs::read(path).map_err(|_| FILE_NOT_OPENED)?;
        let again_hash = Sha256Hex::parse(&hex::encode(Sha256::digest(&again))).map_err(|_| INVALID)?;
        if again_hash != sha256 {
            return Err(CommandError::new(ErrorCode::Conflict));
        }
        let local_path = fs::canonicalize(path).map_err(|_| FILE_NOT_OPENED)?;
        self.finish_ingest(tender_id, &name, amends, &parsed, readability, Some(&local_path))
    }

    /// The pages the worker could read, and its count of those it could not (FR-80).
    fn parse_tender_file(
        &self,
        path: &Path,
        bytes: &[u8],
        sha256: Sha256Hex,
    ) -> Result<(ParsedDocument, ReadabilityReport), CommandError> {
        if let Some(worker) = self.worker_client() {
            let report = worker.preflight(path)?;
            if report.password_protected {
                return Err(FILE_NOT_OPENED);
            }
            let mut parsed = worker.parse(path)?;
            parsed.sha256 = sha256;
            return Ok((parsed, report));
        }
        let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "txt" | "text" | "md" | "markdown") {
            return Err(CommandError::new(ErrorCode::FileTypeNotRead));
        }
        let text = String::from_utf8(bytes.to_vec()).map_err(|_| INVALID)?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if text.trim().is_empty() {
            return Err(INVALID);
        }
        let pages: Vec<ParsedPage> = text
            .split('\u{c}')
            .enumerate()
            .filter_map(|(i, page)| {
                let num = NonZeroU32::new(u32::try_from(i + 1).ok()?)?;
                Some(ParsedPage {
                    number: num,
                    text: page.to_owned(),
                    heading_path: Vec::new(),
                    ocr_used: false,
                    ocr_confidence: None,
                    page_kind: kotev_app::ports::PageKind::Native,
                    blocks: Vec::new(),
                })
            })
            .collect();
        Ok((
            ParsedDocument { sha256, pages, margins: String::new(), ocr_provenance: None },
            ReadabilityReport::default(),
        ))
    }

    fn finish_ingest(
        &self,
        tender_id: WorkpackId,
        name: &NonEmptyText,
        amends: Option<DocId>,
        parsed: &ParsedDocument,
        readability: ReadabilityReport,
        local_path: Option<&Path>,
    ) -> Result<IngestResultView, CommandError> {
        let kind = if amends.is_some() {
            let next_no = self
                .service
                .view(tender_id)?
                .state
                .documents
                .values()
                .filter_map(|d| match d.kind {
                    DocKind::Addendum { addendum_no } => Some(addendum_no),
                    DocKind::Main | DocKind::Annex => None,
                })
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            DocKind::Addendum { addendum_no: next_no }
        } else {
            DocKind::Main
        };
        let generator = self.generator_client(Duration::from_secs(60));
        let telemetry = generator.as_ref().map(|(g, pid)| TelemetryGenerator::new(g, self, *pid));
        let (doc_id, added, superseded) = self.ingest_tender_document_input(crate::app::TenderDocumentInput {
            workpack_id: tender_id,
            file_name: name.clone(),
            kind,
            parsed,
            readability,
            model: telemetry.as_ref().map(|g| g as &dyn kotev_app::ports::TextGenerator),
            local_path,
        })?;
        Ok(IngestResultView {
            doc_id,
            file_name: name.as_str().to_owned(),
            requirements_added: u32::try_from(added).unwrap_or(u32::MAX),
            superseded_count: u32::try_from(superseded).unwrap_or(u32::MAX),
            pages_unreadable: readability.pages_unreadable,
        })
    }

    /// Configures, locks, or unlocks the local passcode lock (FR-74).
    pub fn app_lock_action_view(
        &self,
        action: &str,
        passcode: Option<&str>,
        timeout_minutes: Option<u32>,
    ) -> Result<AppLockStatus, CommandError> {
        match action {
            "status" => Ok(self.app_lock_status()?),
            "lock" => Ok(self.lock_app_now()?),
            "configure" => {
                let code = passcode.ok_or(INVALID)?;
                Ok(self.configure_app_lock(code, timeout_minutes.unwrap_or(15))?)
            }
            "unlock" => {
                let code = passcode.ok_or(INVALID)?;
                if !self.unlock_app(code)? {
                    return Err(NOT_ALLOWED);
                }
                Ok(self.app_lock_status()?)
            }
            _ => Err(INVALID),
        }
    }
}

/// A rule from before rules had an ID is known by a hash of its path, because the path stays in Rust (C-19).
fn scope_id_of(rule: &kotev_store::HeritageFolderRule) -> String {
    rule.folder_id.clone().unwrap_or_else(|| {
        let digest = hex::encode(Sha256::digest(rule.folder_path.as_bytes()));
        format!("scope-{}", &digest[..16])
    })
}

fn heritage_scope_view(rule: &kotev_store::HeritageFolderRule) -> HeritageScopeView {
    let display_name =
        rule.folder_path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or("Folder").to_owned();
    HeritageScopeView {
        scope_id: scope_id_of(rule),
        display_name,
        rule: rule.rule.as_str(),
        updated_at: rule.updated_at,
    }
}
