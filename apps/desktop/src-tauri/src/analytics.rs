//! Enterprise analytics views, FR-105 heritage match rating, `kotev-eval` report ledger import,
//! local `OTel` `GenAI` telemetry wrapper, and Ed25519-signed C-19-clean analytics bundle exports.

use std::fmt::Write as _;
use std::sync::PoisonError;
use std::time::Instant;

use kotev_app::ports::{AuditLog as _, Embedder, GenerationRequest, PortResult, TextGenerator};
use kotev_crypto::Framed;
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{DeviceId, SectionId, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::tender::{NonEmptyText, Sha256Hex};
use kotev_domain::time::{PlainDate, UtcMillis};
use kotev_store::{AiTelemetryEvent, MIN_ROI_COHORT_TENDERS, NewMatchRating, StoredEvalRun};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::owners::owned_section;
use crate::views::{PilotMetricsView, parse_department_name};

const NOT_ALLOWED: CommandError = CommandError::new(ErrorCode::NotAllowed);
const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const ANALYTICS_EXPORT_DOMAIN: &str = "KotevIQ/analytics-export/signature/v1";
const RAPID_ACCEPT_STREAK_WARN: u32 = 3;
const HIGH_OVERRIDE_RATIO_BP_WARN: u16 = 2_000;

fn non_empty(raw: &str) -> Result<NonEmptyText, CommandError> {
    NonEmptyText::new(raw).map_err(|_| INVALID)
}

pub(crate) fn department_str(dept: Department) -> &'static str {
    match dept {
        Department::QaQc => "qa_qc",
        Department::Hse => "hse",
        Department::Finance => "finance",
        Department::CoreTechnical => "core_technical",
        Department::LegalHrNationalContent => "legal_hr_national_content",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MatchRatingAckView {
    pub content_hash: Sha256Hex,
    pub department: Department,
    pub useful: bool,
    pub forgotten: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeptRoiRollupView {
    pub quarter: NonEmptyText,
    pub department: Department,
    pub tender_count: u32,
    pub useful_known: u32,
    pub useful_forgotten: u32,
    pub not_useful: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiModelTelemetryView {
    pub model_name: NonEmptyText,
    pub operation_name: NonEmptyText,
    pub invocations: u32,
    pub errors: u32,
    pub p50_duration_ms: u32,
    pub p95_duration_ms: u32,
    pub median_tok_s_hundredths: Option<u32>,
    pub peak_rss_mib: Option<u32>,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelDeliveryMetricView {
    pub route: NonEmptyText,
    pub attempts: u32,
    pub delivered: u32,
    pub late: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct ReminderSlaView {
    pub total_attempts: u32,
    pub delivered_on_time: u32,
    pub late_deliveries: u32,
    pub failed_attempts: u32,
    pub on_time_bp: Option<u16>,
    pub channels: Vec<ChannelDeliveryMetricView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct PolishRoiView {
    pub proposed: u32,
    pub accepted: u32,
    pub rejected: u32,
    pub accept_rate_bp: Option<u16>,
    pub stale_source_count: u32,
    pub freshness_failures: u32,
    pub confidentiality_failures: u32,
    pub consistency_failures: u32,
    pub coverage_failures: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct AutomationHygieneView {
    pub rapid_accept_count: u32,
    pub max_rapid_accept_streak: u32,
    pub median_review_ms: Option<u32>,
    pub override_count: u32,
    pub live_requirement_count: u32,
    pub override_ratio_bp: u16,
    pub rapid_accept_warning: bool,
    pub high_override_warning: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct JobQueueView {
    pub queued: u32,
    pub running: u32,
    pub done: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderSendCountView {
    pub provider: NonEmptyText,
    pub sends: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct OperationalAnalyticsView {
    pub reminder_sla: ReminderSlaView,
    pub polish_roi: PolishRoiView,
    pub automation_hygiene: AutomationHygieneView,
    pub jobs: JobQueueView,
    pub external_sends: Vec<ProviderSendCountView>,
    pub deadline_change_count: u32,
    pub addendum_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedAnalyticsBundleView {
    pub format: &'static str,
    pub generated_at: UtcMillis,
    pub device_id: DeviceId,
    pub payload_sha256: Sha256Hex,
    pub signature_hex: NonEmptyText,
    pub payload: String,
}

#[derive(Deserialize)]
struct EvalReportRatio {
    part: u32,
    whole: u32,
}

#[derive(Deserialize)]
struct EvalReportScores {
    mandatory_recall: EvalReportRatio,
    decoys_not_found: EvalReportRatio,
    confident_wrong_met: u32,
}

#[derive(Deserialize)]
struct EvalReportCalibration {
    brier_score: f64,
    ece: f64,
}

#[derive(Deserialize)]
struct EvalReportStats {
    calibration: EvalReportCalibration,
    macro_f1_pct: f64,
}

#[derive(Deserialize)]
struct EvalReportInput {
    set: String,
    overall: EvalReportScores,
    #[serde(default)]
    overall_statistics: Option<EvalReportStats>,
}

/// Wraps a local `TextGenerator` to record zero-prose `gen_ai.generate_json` latency and token
/// estimates into `ai_telemetry_ring`.
pub(crate) struct TelemetryGenerator<'a, G: ?Sized> {
    inner: &'a G,
    app: &'a App,
    server_pid: Option<u32>,
}

impl<'a, G: ?Sized> TelemetryGenerator<'a, G> {
    pub(crate) const fn new(inner: &'a G, app: &'a App, server_pid: Option<u32>) -> Self {
        Self { inner, app, server_pid }
    }
}

pub(crate) fn process_rss_mib(pid: Option<u32>) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        let pid = pid?;
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        parse_proc_status_rss_mib(&status)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_status_rss_mib(status: &str) -> Option<u32> {
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    u32::try_from(kib / 1024).ok()
}

impl<G: TextGenerator + ?Sized> TextGenerator for TelemetryGenerator<'_, G> {
    fn generate_json(&self, request: &GenerationRequest) -> PortResult<String> {
        let _turn = self.app.model_turn.lock().unwrap_or_else(PoisonError::into_inner);
        let _generation = self.app.begin_generation();
        let started = Instant::now();
        let in_tokens = approx_tokens(&request.system) + approx_tokens(&request.user);
        let result = self.inner.generate_json(request);
        let duration_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let (out_tokens, error_type) = match &result {
            Ok(out) => (approx_tokens(out), None),
            Err(err) => (0, Some(format!("{:?}", err.kind))),
        };
        let _ = self.app.store.record_ai_telemetry(&AiTelemetryEvent {
            ts: self.app.clock.now(),
            operation_name: "generate_json".to_owned(),
            model_name: self.app.generator_model_name(),
            input_tokens: in_tokens,
            output_tokens: out_tokens,
            duration_ms,
            ttft_ms: None,
            error_type,
            rss_mib: process_rss_mib(self.server_pid),
        });
        result
    }
}

pub(crate) struct TelemetryEmbedder<'a, E: ?Sized> {
    inner: &'a E,
    app: &'a App,
    server_pid: Option<u32>,
}

impl<'a, E: ?Sized> TelemetryEmbedder<'a, E> {
    pub(crate) const fn new(inner: &'a E, app: &'a App, server_pid: Option<u32>) -> Self {
        Self { inner, app, server_pid }
    }
}

impl<E: Embedder + ?Sized> Embedder for TelemetryEmbedder<'_, E> {
    fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
        let started = Instant::now();
        let in_tokens = texts.iter().fold(0_u32, |acc, text| acc.saturating_add(approx_tokens(text)));
        let result = self.inner.embed(texts);
        let duration_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let error_type = result.as_ref().err().map(|err| format!("{:?}", err.kind));
        let model_name =
            kotev_ai::model_for(kotev_ai::ModelRole::Embedding).map_or("embedding", |entry| entry.file_name).to_owned();
        let _ = self.app.store.record_ai_telemetry(&AiTelemetryEvent {
            ts: self.app.clock.now(),
            operation_name: "embeddings".to_owned(),
            model_name,
            input_tokens: in_tokens,
            output_tokens: 0,
            duration_ms,
            ttft_ms: None,
            error_type,
            rss_mib: process_rss_mib(self.server_pid),
        });
        result
    }
}

pub(crate) fn approx_tokens(text: &str) -> u32 {
    let chars = text.chars().count();
    u32::try_from(chars.div_ceil(4)).unwrap_or(u32::MAX)
}

fn ratio_bp(part: u32, whole: u32) -> Option<u16> {
    if whole == 0 {
        return None;
    }
    let bp = (u64::from(part.min(whole)) * 10_000) / u64::from(whole);
    Some(u16::try_from(bp.min(10_000)).unwrap_or(10_000))
}

fn build_hygiene_view(raw: &kotev_store::AutomationHygieneSummary) -> AutomationHygieneView {
    let override_ratio_bp = ratio_bp(raw.override_count, raw.live_requirement_count).unwrap_or(0);
    AutomationHygieneView {
        rapid_accept_count: raw.rapid_accept_count,
        max_rapid_accept_streak: raw.max_rapid_accept_streak,
        median_review_ms: raw.median_review_ms,
        override_count: raw.override_count,
        live_requirement_count: raw.live_requirement_count,
        override_ratio_bp,
        rapid_accept_warning: raw.max_rapid_accept_streak >= RAPID_ACCEPT_STREAK_WARN,
        high_override_warning: raw.live_requirement_count >= 5 && override_ratio_bp > HIGH_OVERRIDE_RATIO_BP_WARN,
    }
}

fn validate_label(raw: &str) -> Result<String, CommandError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 120
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_control)
    {
        return Err(INVALID);
    }
    Ok(trimmed.to_owned())
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "input is clamped to 0.0..=10000.0 before conversion"
)]
fn clamped_bp(value: f64, scale: f64) -> Option<u16> {
    value.is_finite().then(|| (value * scale).round().clamp(0.0, 10_000.0) as u16)
}

impl App {
    pub(crate) fn build_operational_analytics_view(
        &self,
        tender_id: WorkpackId,
    ) -> Result<OperationalAnalyticsView, CommandError> {
        let raw = self.store.operational_analytics(tender_id)?;
        let channels = raw
            .reminder_sla
            .channels
            .into_iter()
            .map(|c| -> Result<ChannelDeliveryMetricView, CommandError> {
                Ok(ChannelDeliveryMetricView {
                    route: non_empty(&c.route)?,
                    attempts: c.attempts,
                    delivered: c.delivered,
                    late: c.late,
                    failed: c.failed,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let reminder_sla = ReminderSlaView {
            total_attempts: raw.reminder_sla.total_attempts,
            delivered_on_time: raw.reminder_sla.delivered_on_time,
            late_deliveries: raw.reminder_sla.late_deliveries,
            failed_attempts: raw.reminder_sla.failed_attempts,
            on_time_bp: ratio_bp(raw.reminder_sla.delivered_on_time, raw.reminder_sla.total_attempts),
            channels,
        };
        let decided_total = raw.polish_roi.accepted.saturating_add(raw.polish_roi.rejected);
        let polish_roi = PolishRoiView {
            proposed: raw.polish_roi.proposed,
            accepted: raw.polish_roi.accepted,
            rejected: raw.polish_roi.rejected,
            accept_rate_bp: ratio_bp(raw.polish_roi.accepted, decided_total),
            stale_source_count: raw.polish_roi.stale_source_count,
            freshness_failures: raw.polish_roi.freshness_failures,
            confidentiality_failures: raw.polish_roi.confidentiality_failures,
            consistency_failures: raw.polish_roi.consistency_failures,
            coverage_failures: raw.polish_roi.coverage_failures,
        };
        let automation_hygiene = build_hygiene_view(&raw.automation_hygiene);
        let jobs = JobQueueView {
            queued: raw.jobs.queued,
            running: raw.jobs.running,
            done: raw.jobs.done,
            failed: raw.jobs.failed,
        };
        let external_sends = raw
            .external_sends_by_provider
            .into_iter()
            .map(|(provider, sends)| Ok(ProviderSendCountView { provider: non_empty(&provider)?, sends }))
            .collect::<Result<Vec<_>, CommandError>>()?;
        Ok(OperationalAnalyticsView {
            reminder_sla,
            polish_roi,
            automation_hygiene,
            jobs,
            external_sends,
            deadline_change_count: raw.deadline_change_count,
            addendum_count: raw.addendum_count,
        })
    }

    pub(crate) fn build_dept_roi_rollups(&self) -> Result<(Vec<DeptRoiRollupView>, u32), CommandError> {
        let all = self.store.dept_roi_rollups()?;
        let mut visible = Vec::new();
        let mut suppressed = 0u32;
        for row in all {
            if row.tender_count < MIN_ROI_COHORT_TENDERS {
                suppressed = suppressed.saturating_add(1);
                continue;
            }
            let Some(department) = parse_department_name(&row.department) else { continue };
            visible.push(DeptRoiRollupView {
                quarter: non_empty(&row.quarter)?,
                department,
                tender_count: row.tender_count,
                useful_known: row.useful_known,
                useful_forgotten: row.useful_forgotten,
                not_useful: row.not_useful,
            });
        }
        Ok((visible, suppressed))
    }

    pub(crate) fn build_ai_telemetry_views(&self) -> Result<Vec<AiModelTelemetryView>, CommandError> {
        self.store
            .ai_telemetry_summary()?
            .into_iter()
            .map(|row| -> Result<AiModelTelemetryView, CommandError> {
                Ok(AiModelTelemetryView {
                    model_name: non_empty(&row.model_name)?,
                    operation_name: non_empty(&row.operation_name)?,
                    invocations: row.invocations,
                    errors: row.errors,
                    p50_duration_ms: row.p50_duration_ms,
                    p95_duration_ms: row.p95_duration_ms,
                    median_tok_s_hundredths: row.median_tok_s_hundredths,
                    peak_rss_mib: row.peak_rss_mib,
                    total_input_tokens: row.total_input_tokens,
                    total_output_tokens: row.total_output_tokens,
                })
            })
            .collect()
    }

    /// Records a department lead's FR-105 useful / useful-and-forgotten rating for a local heritage
    /// hit identified strictly by `content_hash` (never a file path; C-11, C-19).
    pub fn rate_heritage_match(
        &self,
        tender_id: WorkpackId,
        section_id: SectionId,
        content_hash: Sha256Hex,
        useful: bool,
        forgotten: bool,
    ) -> Result<MatchRatingAckView, CommandError> {
        if forgotten && !useful {
            return Err(INVALID);
        }
        let key_id = self.actor()?.key_id;
        let (_, state) = self.tender(tender_id)?;
        let section = owned_section(&state, key_id, section_id).map_err(|_| NOT_ALLOWED)?;
        let dept = section.department;
        self.store.record_match_rating(&NewMatchRating {
            rating_id: self.ids.next(),
            tender_id,
            department: department_str(dept),
            file_id: content_hash.as_str(),
            useful,
            forgotten,
            at: self.clock.now(),
        })?;
        Ok(MatchRatingAckView { content_hash, department: dept, useful, forgotten })
    }

    /// Imports a verified `kotev-eval --report` JSON file into the local eval run ledger (Authority only).
    #[expect(clippy::too_many_arguments, reason = "explicit report provenance metadata fields")]
    pub fn import_eval_report(
        &self,
        tender_id: WorkpackId,
        payload: &str,
        dataset_kind: &str,
        mode: &str,
        measured_on: PlainDate,
        median_tok_s_hundredths: Option<u32>,
        peak_rss_mib: Option<u32>,
    ) -> Result<PilotMetricsView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let _ = self.tender(tender_id)?;
        let kind = match dataset_kind.trim().to_ascii_lowercase().as_str() {
            "synthetic" => "synthetic",
            "pilot" => "pilot",
            _ => return Err(INVALID),
        };
        let clean_mode = validate_label(mode)?;
        let report: EvalReportInput = serde_json::from_str(payload).map_err(|_| INVALID)?;
        let fixture_id = validate_label(&format!("kotev-eval {} set", report.set))?;
        let (brier_bp, ece_bp, macro_f1_bp) = match report.overall_statistics {
            Some(st) => (
                clamped_bp(st.calibration.brier_score, 10_000.0),
                clamped_bp(st.calibration.ece, 10_000.0),
                clamped_bp(st.macro_f1_pct, 100.0),
            ),
            None => (None, None, None),
        };
        self.store.save_eval_run(&StoredEvalRun {
            run_id: self.ids.next(),
            fixture_id,
            dataset_kind: kind.to_owned(),
            mode: clean_mode,
            requirements_scored: report.overall.mandatory_recall.whole,
            confident_wrong_met: report.overall.confident_wrong_met,
            decoy_passed: report.overall.decoys_not_found.part,
            decoy_total: report.overall.decoys_not_found.whole,
            median_tok_s_hundredths,
            peak_rss_mib,
            brier_bp,
            ece_bp,
            macro_f1_bp,
            measured_on,
            imported_at: self.clock.now(),
        })?;
        self.pilot_metrics(tender_id)
    }
}

fn format_analytics_csv(
    metrics: &PilotMetricsView,
    detail: &crate::views::ReadinessDetailView,
    logs: &[kotev_store::SuccessLogEntry],
) -> String {
    let mut csv = String::from("section,key,metric,value\n");
    let count_of = |o: kotev_store::TenderOutcome| logs.iter().filter(|l| l.outcome == o).count();
    let _ = writeln!(csv, "portfolio,outcomes,total_logged,{}", logs.len());
    let _ = writeln!(csv, "portfolio,outcomes,won,{}", count_of(kotev_store::TenderOutcome::Won));
    let _ = writeln!(csv, "portfolio,outcomes,lost,{}", count_of(kotev_store::TenderOutcome::Lost));
    let _ = writeln!(csv, "portfolio,outcomes,withdrawn,{}", count_of(kotev_store::TenderOutcome::Withdrawn));
    let _ = writeln!(csv, "portfolio,outcomes,no_bid,{}", count_of(kotev_store::TenderOutcome::NoBid));
    let _ = writeln!(csv, "advisory,current,open_gates,{}", detail.bid_advisory.open_gate_count);
    if let Some(bp) = detail.bid_advisory.current_bp {
        let _ = writeln!(csv, "advisory,current,readiness_bp,{bp}");
    }
    for row in &metrics.useful_forgotten {
        let d = department_str(row.department);
        let _ = writeln!(csv, "fr105,{d},useful_forgotten,{}", row.useful_forgotten);
        let _ = writeln!(csv, "fr105,{d},useful_known,{}", row.useful_known);
        let _ = writeln!(csv, "fr105,{d},not_useful,{}", row.not_useful);
    }
    for row in &metrics.dept_roi_rollups {
        let d = department_str(row.department);
        let _ = writeln!(csv, "roi_rollup,{}:{d},tender_count,{}", row.quarter, row.tender_count);
        let _ = writeln!(csv, "roi_rollup,{}:{d},useful_forgotten,{}", row.quarter, row.useful_forgotten);
    }
    for score in &metrics.blind_scores {
        let key = format!("{}:{}:{}", score.tender_id, score.round, score.evaluator);
        let _ = writeln!(csv, "blind_test,{key},original_bp,{}", score.original_bp);
        let _ = writeln!(csv, "blind_test,{key},polished_bp,{}", score.polished_bp);
        let _ = writeln!(csv, "blind_test,{key},rail_bp,{}", score.rail_bp);
        let _ = writeln!(csv, "blind_test,{key},agreed_gap_bp,{}", score.agreed_gap_bp);
        let _ = writeln!(csv, "blind_test,{key},no_answer_found,{}", score.no_answer_found);
    }
    let _ = writeln!(
        csv,
        "hygiene,polish,rapid_accept_count,{}",
        metrics.operational_analytics.automation_hygiene.rapid_accept_count
    );
    let _ = writeln!(
        csv,
        "hygiene,requirements,override_ratio_bp,{}",
        metrics.operational_analytics.automation_hygiene.override_ratio_bp
    );
    csv
}

impl App {
    /// Exports an Ed25519-signed deterministic JSON or CSV analytics bundle verified free of local
    /// file paths and tender prose (Authority only; C-14, C-19, AN-20).
    pub fn export_analytics_bundle(
        &self,
        tender_id: WorkpackId,
        format: &str,
    ) -> Result<SignedAnalyticsBundleView, CommandError> {
        let actor = self.actor()?;
        if !actor.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let fmt_tag: &'static str = match format.trim().to_ascii_lowercase().as_str() {
            "json" => "json",
            "csv" => "csv",
            _ => return Err(INVALID),
        };
        let metrics = self.pilot_metrics(tender_id)?;
        let detail = self.readiness_detail(tender_id)?;
        let logs = self.store.success_logs()?;
        let now = self.clock.now();

        let payload = if fmt_tag == "json" {
            let count_of = |o: kotev_store::TenderOutcome| logs.iter().filter(|l| l.outcome == o).count();
            // The title of a tender stays here (C-19). Its ID tells the scores of two tenders apart.
            let blind_scores: Vec<_> = metrics
                .blind_scores
                .iter()
                .map(|score| {
                    serde_json::json!({
                        "tender_id": score.tender_id,
                        "round": score.round,
                        "evaluator": score.evaluator,
                        "original_bp": score.original_bp,
                        "polished_bp": score.polished_bp,
                        "rail_bp": score.rail_bp,
                        "agreed_gap_bp": score.agreed_gap_bp,
                        "no_answer_found": score.no_answer_found,
                    })
                })
                .collect();
            let clean_bundle = serde_json::json!({
                "schema_version": 2,
                "generated_at": now,
                "tender_id": tender_id,
                "dataset_kind": metrics.dataset_kind,
                "forecast": detail.forecast,
                "bid_advisory": detail.bid_advisory,
                "useful_forgotten": metrics.useful_forgotten,
                "dept_roi_rollups": metrics.dept_roi_rollups,
                "suppressed_roi_cohorts": metrics.suppressed_roi_cohorts,
                "blind_scores": blind_scores,
                "benchmark_runs": metrics.benchmark_runs,
                "ai_telemetry": metrics.ai_telemetry,
                "operational_analytics": metrics.operational_analytics,
                "portfolio_outcomes": {
                    "total_logged": logs.len(),
                    "won": count_of(kotev_store::TenderOutcome::Won),
                    "lost": count_of(kotev_store::TenderOutcome::Lost),
                    "withdrawn": count_of(kotev_store::TenderOutcome::Withdrawn),
                    "no_bid": count_of(kotev_store::TenderOutcome::NoBid),
                }
            });
            serde_json::to_string_pretty(&clean_bundle).map_err(|_| INVALID)?
        } else {
            format_analytics_csv(&metrics, &detail, &logs)
        };

        let digest_hex = hex::encode(Sha256::digest(payload.as_bytes()));
        let payload_sha256 = Sha256Hex::parse(&digest_hex).map_err(|_| INVALID)?;
        let device_id = self.identity.device_id();
        let framed = Framed::new(
            ANALYTICS_EXPORT_DOMAIN,
            &[
                fmt_tag.as_bytes(),
                device_id.get().get().as_bytes(),
                &now.get().to_be_bytes(),
                payload_sha256.as_str().as_bytes(),
            ],
        );
        let signature = self.identity.sign(&framed);
        let signature_hex = non_empty(&hex::encode(signature.to_bytes()))?;

        self.store.append(AuditEntry {
            ts: now,
            actor_key_id: actor.key_id,
            event_type: non_empty("AnalyticsExported")?,
            object_id: Some(tender_id.to_string()),
            payload_hash: payload_sha256.clone(),
        })?;

        Ok(SignedAnalyticsBundleView {
            format: fmt_tag,
            generated_at: now,
            device_id,
            payload_sha256,
            signature_hex,
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_status_rss_parser_reads_mib_and_handles_missing_values() {
        let sample = "Name:\tkotev\nVmPeak:\t512000 kB\nVmRSS:\t262144 kB\n";
        assert_eq!(parse_proc_status_rss_mib(sample), Some(256));
        assert_eq!(parse_proc_status_rss_mib("Name:\tkotev\n"), None);
        assert_eq!(parse_proc_status_rss_mib("VmRSS:\tnot-a-number kB\n"), None);
    }

    #[test]
    fn telemetry_generator_and_embedder_record_zero_prose_metrics() {
        struct FakeGen;
        impl TextGenerator for FakeGen {
            fn generate_json(&self, _: &GenerationRequest) -> PortResult<String> {
                Ok(r#"{"ok":true}"#.to_owned())
            }
        }
        struct FakeEmb;
        impl Embedder for FakeEmb {
            fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
                Ok(vec![vec![0.5; kotev_store::EMBEDDING_DIM]; texts.len()])
            }
        }
        let root = tempfile::tempdir().unwrap();
        let workpack_dir = root.path().join("workpack");
        std::fs::create_dir(&workpack_dir).unwrap();
        let app = App::open(
            &crate::app::Config { data_dir: root.path().join("data"), workpack_dir },
            crate::app::Platform {
                secrets: std::sync::Arc::new(crate::secrets::MemorySecretStore::default()),
                clock: std::sync::Arc::new(kotev_testkit::fakes::ManualClock::at(kotev_testkit::fixtures::ts(
                    "2027-02-01T08:00:00Z",
                ))),
                ids: std::sync::Arc::new(kotev_testkit::fakes::SeqIds::from(1_000)),
                entropy: std::sync::Arc::new(kotev_crypto::OsEntropy),
                time_zone: kotev_testkit::fixtures::tz("Africa/Lagos"),
            },
        )
        .unwrap();
        assert_eq!(process_rss_mib(None), None);
        app.attach_mode_a_with_pids(
            Some("http://127.0.0.1:1/".to_owned()),
            Some("Phi-4-mini-instruct-Q4_K_M.gguf"),
            Some(std::process::id()),
            Some("http://127.0.0.1:2/".to_owned()),
            Some(std::process::id()),
            "session-key".to_owned(),
        );
        let generator = TelemetryGenerator::new(&FakeGen, &app, Some(std::process::id()));
        let req = GenerationRequest {
            system: "sys prompt".to_owned(),
            user: "secret tender prose".to_owned(),
            json_schema: "{}".to_owned(),
            max_tokens: 32,
        };
        assert!(generator.generate_json(&req).is_ok());
        let emb = TelemetryEmbedder::new(&FakeEmb, &app, Some(std::process::id()));
        assert!(emb.embed(&["secret heritage chunk"]).is_ok());

        let summary = app.store.ai_telemetry_summary().unwrap();
        let gen_row = summary.iter().find(|r| r.operation_name == "generate_json").unwrap();
        let emb_row = summary.iter().find(|r| r.operation_name == "embeddings").unwrap();
        assert_eq!(gen_row.model_name, "Phi-4-mini-instruct-Q4_K_M.gguf");
        assert_eq!(gen_row.invocations, 1);
        assert_eq!(gen_row.errors, 0);
        assert_eq!(emb_row.model_name, "bge-m3-q8_0.gguf");
        assert_eq!(emb_row.invocations, 1);
        assert_eq!(emb_row.errors, 0);
        if cfg!(target_os = "linux") {
            assert!(gen_row.peak_rss_mib.is_some());
            assert!(emb_row.peak_rss_mib.is_some());
        }
    }

    #[test]
    fn generation_turn_evicts_worker_only_on_conflicting_ram_tiers() {
        use kotev_app::ports::DocumentParser as _;

        let root = tempfile::tempdir().unwrap();
        let workpack_dir = root.path().join("workpack");
        std::fs::create_dir(&workpack_dir).unwrap();
        let app = App::open(
            &crate::app::Config { data_dir: root.path().join("data"), workpack_dir },
            crate::app::Platform {
                secrets: std::sync::Arc::new(crate::secrets::MemorySecretStore::default()),
                clock: std::sync::Arc::new(kotev_testkit::fakes::ManualClock::at(kotev_testkit::fixtures::ts(
                    "2027-02-01T08:00:00Z",
                ))),
                ids: std::sync::Arc::new(kotev_testkit::fakes::SeqIds::from(2_000)),
                entropy: std::sync::Arc::new(kotev_crypto::OsEntropy),
                time_zone: kotev_testkit::fixtures::tz("Africa/Lagos"),
            },
        )
        .unwrap();
        let worker = app.worker_client().expect("worker should be configured");
        let sample = root.path().join("sample.txt");
        std::fs::write(&sample, "The contractor shall supply ISO 9001.").unwrap();

        let _ = worker.preflight(&sample).unwrap();
        assert!(worker.is_worker_running());
        let turn_32 = app.begin_generation_for_tier(kotev_ai::Tier::Ram32Gb);
        assert!(worker.is_worker_running(), "32 GiB tier must keep worker running during generation");
        drop(turn_32);

        let turn_16 = app.begin_generation_for_tier(kotev_ai::Tier::Ram16Gb);
        assert!(!worker.is_worker_running(), "16 GiB tier must evict worker during generation");
        drop(turn_16);

        let _ = worker.preflight(&sample).unwrap();
        assert!(worker.is_worker_running());
        let turn_8 = app.begin_generation_for_tier(kotev_ai::Tier::Ram8Gb);
        assert!(!worker.is_worker_running(), "8 GiB tier must evict worker during generation");
        drop(turn_8);
    }
}
