//! Enterprise analytics views, FR-105 heritage match rating, FR-100 blind evaluator scorecard
//! import (CSV/JSON), `kotev-eval` report ledger import, local `OTel` `GenAI` telemetry wrapper,
//! and Ed25519-signed C-19-clean analytics bundle exports.

use std::fmt::Write as _;
use std::sync::PoisonError;
use std::time::Instant;

use kotev_app::ports::{AuditLog as _, GenerationRequest, PortResult, TextGenerator};
use kotev_crypto::Framed;
use kotev_domain::audit::AuditEntry;
use kotev_domain::ids::{DeviceId, SectionId, WorkpackId};
use kotev_domain::org::Department;
use kotev_domain::readiness::Band;
use kotev_domain::tender::{NonEmptyText, Sha256Hex};
use kotev_domain::time::{PlainDate, UtcMillis};
use kotev_store::{AiTelemetryEvent, MIN_ROI_COHORT_TENDERS, NewMatchRating, StoredEvalRun, StoredEvaluatorScorecard};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::owners::owned_section;
use crate::views::{EvaluatorAgreementView, PilotMetricsView, parse_department_name};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct EvaluatorAgreementSummaryView {
    pub tender_count: u32,
    pub mean_abs_delta_bp: u32,
    pub signed_bias_bp: i32,
    pub gates_matched_count: u32,
    pub cohens_kappa_thousandths: Option<i32>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ImportScorecardsResultView {
    pub imported: u32,
    pub total_scorecards: u32,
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
#[serde(deny_unknown_fields)]
struct ScorecardRowInput {
    tender_label: String,
    rail_basis_points: u16,
    rail_band: Band,
    blind_evaluator_basis_points: u16,
    blind_evaluator_band: Band,
    gates_matched: bool,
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
}

impl<'a, G: ?Sized> TelemetryGenerator<'a, G> {
    pub(crate) const fn new(inner: &'a G, app: &'a App) -> Self {
        Self { inner, app }
    }
}

impl<G: TextGenerator + ?Sized> TextGenerator for TelemetryGenerator<'_, G> {
    fn generate_json(&self, request: &GenerationRequest) -> PortResult<String> {
        let _turn = self.app.model_turn.lock().unwrap_or_else(PoisonError::into_inner);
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
            model_name: "Qwen3-8B-Q4_K_M.gguf".to_owned(),
            input_tokens: in_tokens,
            output_tokens: out_tokens,
            duration_ms,
            ttft_ms: None,
            error_type,
            rss_mib: None,
        });
        result
    }
}

pub(crate) fn approx_tokens(text: &str) -> u32 {
    let chars = text.chars().count();
    u32::try_from(chars.div_ceil(4)).unwrap_or(u32::MAX)
}

pub(crate) fn build_evaluator_summary(rows: &[EvaluatorAgreementView]) -> EvaluatorAgreementSummaryView {
    let n = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    if n == 0 {
        return EvaluatorAgreementSummaryView::default();
    }
    let abs_sum: u64 = rows.iter().map(|r| u64::from(r.delta_bp.unsigned_abs())).sum();
    let signed_sum: i64 = rows.iter().map(|r| i64::from(r.delta_bp)).sum();
    let gates_matched_count = u32::try_from(rows.iter().filter(|r| r.gates_matched).count()).unwrap_or(u32::MAX);
    let mean_abs_delta_bp = u32::try_from(abs_sum / u64::from(n)).unwrap_or(u32::MAX);
    let signed_bias_bp = i32::try_from(signed_sum / i64::from(n)).unwrap_or(0);
    let cohens_kappa_thousandths = cohens_kappa_thousandths(rows);
    EvaluatorAgreementSummaryView {
        tender_count: n,
        mean_abs_delta_bp,
        signed_bias_bp,
        gates_matched_count,
        cohens_kappa_thousandths,
    }
}

fn cohens_kappa_thousandths(rows: &[EvaluatorAgreementView]) -> Option<i32> {
    if rows.is_empty() {
        return None;
    }
    let idx = |b: Band| match b {
        Band::NoGo => 0usize,
        Band::Intermediate => 1usize,
        Band::Go => 2usize,
    };
    let mut matrix = [[0usize; 3]; 3];
    for r in rows {
        matrix[idx(r.rail_band)][idx(r.blind_evaluator_band)] += 1;
    }
    let as_f = |v: usize| f64::from(u32::try_from(v).unwrap_or(u32::MAX));
    let n = as_f(rows.len());
    let agree: usize = (0..3).map(|i| matrix[i][i]).sum();
    let po = as_f(agree) / n;
    let mut pe = 0.0;
    for i in 0..3 {
        let row_sum: usize = matrix[i].iter().sum();
        let col_sum: usize = (0..3).map(|r| matrix[r][i]).sum();
        pe += (as_f(row_sum) / n) * (as_f(col_sum) / n);
    }
    let kappa = if (1.0 - pe).abs() < 1e-12 { 1.0 } else { (po - pe) / (1.0 - pe) };
    #[expect(clippy::cast_possible_truncation, reason = "kappa is bounded in -1.0..=1.0, scaled by 1000")]
    Some((kappa.clamp(-1.0, 1.0) * 1_000.0).round() as i32)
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

fn parse_band_str(raw: &str) -> Result<Band, CommandError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "go" => Ok(Band::Go),
        "intermediate" => Ok(Band::Intermediate),
        "no_go" => Ok(Band::NoGo),
        _ => Err(INVALID),
    }
}

fn parse_bool_str(raw: &str) -> Result<bool, CommandError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(INVALID),
    }
}

fn parse_csv_scorecards(payload: &str) -> Result<Vec<ScorecardRowInput>, CommandError> {
    let mut rows = Vec::new();
    for (idx, line) in payload.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if idx == 0 && cols.first().is_some_and(|c| c.eq_ignore_ascii_case("tender_label")) {
            continue;
        }
        if cols.len() != 6 {
            return Err(INVALID);
        }
        let rail_basis_points: u16 = cols[1].parse().map_err(|_| INVALID)?;
        let blind_evaluator_basis_points: u16 = cols[3].parse().map_err(|_| INVALID)?;
        if rail_basis_points > 10_000 || blind_evaluator_basis_points > 10_000 {
            return Err(INVALID);
        }
        rows.push(ScorecardRowInput {
            tender_label: validate_label(cols[0])?,
            rail_basis_points,
            rail_band: parse_band_str(cols[2])?,
            blind_evaluator_basis_points,
            blind_evaluator_band: parse_band_str(cols[4])?,
            gates_matched: parse_bool_str(cols[5])?,
        });
    }
    if rows.is_empty() {
        return Err(INVALID);
    }
    Ok(rows)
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

    /// Imports FR-100 blind evaluator scorecards in CSV or JSON format (Authority only, zero prose).
    pub fn import_evaluator_scorecards(
        &self,
        format: &str,
        payload: &str,
    ) -> Result<ImportScorecardsResultView, CommandError> {
        if !self.actor()?.is_authority() {
            return Err(NOT_ALLOWED);
        }
        let rows: Vec<ScorecardRowInput> = match format.trim().to_ascii_lowercase().as_str() {
            "csv" => parse_csv_scorecards(payload)?,
            "json" => {
                let parsed: Vec<ScorecardRowInput> = serde_json::from_str(payload).map_err(|_| INVALID)?;
                if parsed.is_empty() {
                    return Err(INVALID);
                }
                for row in &parsed {
                    let _ = validate_label(&row.tender_label)?;
                    if row.rail_basis_points > 10_000 || row.blind_evaluator_basis_points > 10_000 {
                        return Err(INVALID);
                    }
                }
                parsed
            }
            _ => return Err(INVALID),
        };
        let now = self.clock.now();
        let mut imported = 0u32;
        for row in rows {
            let label = validate_label(&row.tender_label)?;
            self.store.save_evaluator_scorecard(&StoredEvaluatorScorecard {
                scorecard_id: self.ids.next(),
                tender_label: label,
                rail_basis_points: row.rail_basis_points,
                rail_band: row.rail_band,
                blind_evaluator_basis_points: row.blind_evaluator_basis_points,
                blind_evaluator_band: row.blind_evaluator_band,
                gates_matched: row.gates_matched,
                imported_at: now,
            })?;
            imported = imported.saturating_add(1);
        }
        let total_scorecards = u32::try_from(self.store.evaluator_scorecards()?.len()).unwrap_or(u32::MAX);
        Ok(ImportScorecardsResultView { imported, total_scorecards })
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
    let _ = writeln!(csv, "evaluator,summary,tender_count,{}", metrics.evaluator_summary.tender_count);
    let _ = writeln!(csv, "evaluator,summary,mean_abs_delta_bp,{}", metrics.evaluator_summary.mean_abs_delta_bp);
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
            let clean_bundle = serde_json::json!({
                "schema_version": 1,
                "generated_at": now,
                "tender_id": tender_id,
                "dataset_kind": metrics.dataset_kind,
                "forecast": detail.forecast,
                "bid_advisory": detail.bid_advisory,
                "useful_forgotten": metrics.useful_forgotten,
                "dept_roi_rollups": metrics.dept_roi_rollups,
                "suppressed_roi_cohorts": metrics.suppressed_roi_cohorts,
                "evaluator_summary": metrics.evaluator_summary,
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
