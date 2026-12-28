//! Local enterprise analytics persistence: readiness stamps/snapshots, FR-100 blind evaluator
//! scorecards, `kotev-eval` ledger rows, k-anonymous department ROI rollups, `OTel` `GenAI` ring
//! buffer, and operational telemetry aggregations. All tables stay strictly local and never hold
//! file paths or tender prose (C-11, C-12, C-13, C-19).

use std::collections::BTreeMap;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::ids::{Uuid7, WorkpackId};
use kotev_domain::readiness::Band;
use kotev_domain::time::{PlainDate, UtcMillis};
use rusqlite::{OptionalExtension, params};

use crate::{Store, db};

const MAX_AI_TELEMETRY_ROWS: i64 = 2_000;
/// NIST SP 800-226 minimum cohort size for surfacing rolled-up department ROI after shred.
pub const MIN_ROI_COHORT_TENDERS: u32 = 5;
/// Consecutive Final Polish accept decisions faster than this threshold flag automation-bias risk.
pub const RAPID_ACCEPT_THRESHOLD_MS: i64 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenderAnalyticsStamp {
    pub first_go_at: Option<UtcMillis>,
    pub submitted_score_bps: Option<u16>,
    pub submitted_gate_blocks: u32,
    pub submitted_dept_scores_json: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TenderReadinessPoint {
    pub score_bp: u16,
    pub band: Band,
    pub blocked: bool,
    /// The score without the mandatory gates. Points from before 0024 have none.
    pub others_bp: Option<u16>,
    pub open_gates: Option<u32>,
    pub computed_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvaluatorScorecard {
    pub scorecard_id: Uuid7,
    pub tender_label: String,
    pub rail_basis_points: u16,
    pub rail_band: Band,
    pub blind_evaluator_basis_points: u16,
    pub blind_evaluator_band: Band,
    pub gates_matched: bool,
    pub imported_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvalRun {
    pub run_id: Uuid7,
    pub fixture_id: String,
    pub dataset_kind: String,
    pub mode: String,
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
    pub imported_at: UtcMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeptRoiRollup {
    pub quarter: String,
    pub department: String,
    pub tender_count: u32,
    pub useful_known: u32,
    pub useful_forgotten: u32,
    pub not_useful: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiTelemetryEvent {
    pub ts: UtcMillis,
    pub operation_name: String,
    pub model_name: String,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub duration_ms: u32,
    pub ttft_ms: Option<u32>,
    pub error_type: Option<String>,
    pub rss_mib: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiModelTelemetrySummary {
    pub model_name: String,
    pub operation_name: String,
    pub invocations: u32,
    pub errors: u32,
    pub p50_duration_ms: u32,
    pub p95_duration_ms: u32,
    pub median_tok_s_hundredths: Option<u32>,
    pub peak_rss_mib: Option<u32>,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelDeliveryMetric {
    pub route: String,
    pub attempts: u32,
    pub delivered: u32,
    pub late: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReminderSlaSummary {
    pub total_attempts: u32,
    pub delivered_on_time: u32,
    pub late_deliveries: u32,
    pub failed_attempts: u32,
    pub channels: Vec<ChannelDeliveryMetric>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PolishRoiSummary {
    pub proposed: u32,
    pub accepted: u32,
    pub rejected: u32,
    pub stale_source_count: u32,
    pub freshness_failures: u32,
    pub confidentiality_failures: u32,
    pub consistency_failures: u32,
    pub coverage_failures: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AutomationHygieneSummary {
    pub rapid_accept_count: u32,
    pub max_rapid_accept_streak: u32,
    pub median_review_ms: Option<u32>,
    pub override_count: u32,
    pub live_requirement_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JobQueueSummary {
    pub queued: u32,
    pub running: u32,
    pub done: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OperationalAnalytics {
    pub reminder_sla: ReminderSlaSummary,
    pub polish_roi: PolishRoiSummary,
    pub automation_hygiene: AutomationHygieneSummary,
    pub jobs: JobQueueSummary,
    pub external_sends_by_provider: BTreeMap<String, u32>,
    pub deadline_change_count: u32,
    pub addendum_count: u32,
}

fn parse_band(raw: &str) -> PortResult<Band> {
    match raw {
        "go" => Ok(Band::Go),
        "intermediate" => Ok(Band::Intermediate),
        "no_go" => Ok(Band::NoGo),
        _ => Err(corrupt("band")),
    }
}

const fn band_str(band: Band) -> &'static str {
    match band {
        Band::Go => "go",
        Band::Intermediate => "intermediate",
        Band::NoGo => "no_go",
    }
}

fn u32_of(value: i64, field: &'static str) -> PortResult<u32> {
    u32::try_from(value).map_err(|_| corrupt(field))
}

fn u16_of(value: i64, field: &'static str) -> PortResult<u16> {
    u16::try_from(value).map_err(|_| corrupt(field))
}

const fn corrupt(field: &'static str) -> PortError {
    PortError::new(PortErrorKind::Corrupt, field)
}

fn percentile_u32(sorted: &[u32], numerator: usize, denominator: usize) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len().saturating_sub(1)) * numerator) / denominator;
    sorted.get(idx).copied().unwrap_or(0)
}

impl Store {
    pub fn tender_analytics_stamp(&self, tender_id: WorkpackId) -> PortResult<Option<TenderAnalyticsStamp>> {
        self.with_read_conn(|conn| {
            let row = conn
                .query_row(
                    "SELECT first_go_at, submitted_score_bps, submitted_gate_blocks, submitted_dept_scores_json
                     FROM tender_analytics_stamp WHERE tender_id = ?1",
                    [tender_id.to_string()],
                    |row| {
                        Ok((
                            row.get::<_, Option<i64>>(0)?,
                            row.get::<_, Option<i64>>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, Option<String>>(3)?,
                        ))
                    },
                )
                .optional()
                .map_err(db("read tender analytics stamp"))?;
            row.map(|(first_go, score, blocks, dept_json)| {
                Ok(TenderAnalyticsStamp {
                    first_go_at: first_go.map(UtcMillis::new).transpose().map_err(|_| corrupt("first_go_at"))?,
                    submitted_score_bps: score.map(|v| u16_of(v, "submitted_score_bps")).transpose()?,
                    submitted_gate_blocks: u32_of(blocks, "submitted_gate_blocks")?,
                    submitted_dept_scores_json: dept_json,
                })
            })
            .transpose()
        })
    }

    pub fn tender_readiness_snapshots(&self, tender_id: WorkpackId) -> PortResult<Vec<TenderReadinessPoint>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT score_bp, band, blocked, others_bp, open_gates, computed_at
                     FROM tender_readiness_snapshot
                     WHERE tender_id = ?1
                     ORDER BY snapshot_id ASC",
                )
                .map_err(db("read tender readiness snapshots"))?;
            let rows = stmt
                .query_map([tender_id.to_string()], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                        row.get::<_, Option<i64>>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                })
                .map_err(db("read tender readiness snapshots"))?;
            let mut out = Vec::new();
            for row in rows {
                let (score_bp, band, blocked, others_bp, open_gates, computed_at) =
                    row.map_err(db("read a readiness snapshot"))?;
                out.push(TenderReadinessPoint {
                    score_bp: u16_of(score_bp, "score_bp")?,
                    band: parse_band(&band)?,
                    blocked,
                    others_bp: others_bp.map(|bp| u16_of(bp, "others_bp")).transpose()?,
                    open_gates: open_gates.map(|gates| u32_of(gates, "open_gates")).transpose()?,
                    computed_at: UtcMillis::new(computed_at).map_err(|_| corrupt("computed_at"))?,
                });
            }
            Ok(out)
        })
    }

    pub fn save_evaluator_scorecard(&self, card: &StoredEvaluatorScorecard) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO evaluator_scorecard (
                    scorecard_id, tender_label, rail_basis_points, rail_band,
                    blind_evaluator_basis_points, blind_evaluator_band, gates_matched, imported_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (tender_label) DO UPDATE SET
                    rail_basis_points = excluded.rail_basis_points,
                    rail_band = excluded.rail_band,
                    blind_evaluator_basis_points = excluded.blind_evaluator_basis_points,
                    blind_evaluator_band = excluded.blind_evaluator_band,
                    gates_matched = excluded.gates_matched,
                    imported_at = excluded.imported_at",
                params![
                    card.scorecard_id.to_string(),
                    card.tender_label,
                    i64::from(card.rail_basis_points),
                    band_str(card.rail_band),
                    i64::from(card.blind_evaluator_basis_points),
                    band_str(card.blind_evaluator_band),
                    i64::from(card.gates_matched),
                    card.imported_at.get(),
                ],
            )
            .map_err(db("save an evaluator scorecard"))?;
            Ok(())
        })
    }

    pub fn evaluator_scorecards(&self) -> PortResult<Vec<StoredEvaluatorScorecard>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT scorecard_id, tender_label, rail_basis_points, rail_band,
                            blind_evaluator_basis_points, blind_evaluator_band, gates_matched, imported_at
                     FROM evaluator_scorecard ORDER BY imported_at DESC, tender_label ASC",
                )
                .map_err(db("read evaluator scorecards"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                })
                .map_err(db("read evaluator scorecards"))?;
            let mut out = Vec::new();
            for row in rows {
                let (sid, label, rail_bp, rail_band, blind_bp, blind_band, gates, imported) =
                    row.map_err(db("read an evaluator scorecard"))?;
                out.push(StoredEvaluatorScorecard {
                    scorecard_id: sid.parse().map_err(|_| corrupt("scorecard_id"))?,
                    tender_label: label,
                    rail_basis_points: u16_of(rail_bp, "rail_basis_points")?,
                    rail_band: parse_band(&rail_band)?,
                    blind_evaluator_basis_points: u16_of(blind_bp, "blind_evaluator_basis_points")?,
                    blind_evaluator_band: parse_band(&blind_band)?,
                    gates_matched: gates != 0,
                    imported_at: UtcMillis::new(imported).map_err(|_| corrupt("imported_at"))?,
                });
            }
            Ok(out)
        })
    }

    pub fn save_eval_run(&self, run: &StoredEvalRun) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO eval_run_ledger (
                    run_id, fixture_id, dataset_kind, mode, requirements_scored, confident_wrong_met,
                    decoy_passed, decoy_total, median_tok_s_hundredths, peak_rss_mib,
                    brier_bp, ece_bp, macro_f1_bp, measured_on, imported_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT (run_id) DO UPDATE SET
                    fixture_id = excluded.fixture_id,
                    dataset_kind = excluded.dataset_kind,
                    mode = excluded.mode,
                    requirements_scored = excluded.requirements_scored,
                    confident_wrong_met = excluded.confident_wrong_met,
                    decoy_passed = excluded.decoy_passed,
                    decoy_total = excluded.decoy_total,
                    median_tok_s_hundredths = excluded.median_tok_s_hundredths,
                    peak_rss_mib = excluded.peak_rss_mib,
                    brier_bp = excluded.brier_bp,
                    ece_bp = excluded.ece_bp,
                    macro_f1_bp = excluded.macro_f1_bp,
                    measured_on = excluded.measured_on,
                    imported_at = excluded.imported_at",
                params![
                    run.run_id.to_string(),
                    run.fixture_id,
                    run.dataset_kind,
                    run.mode,
                    i64::from(run.requirements_scored),
                    i64::from(run.confident_wrong_met),
                    i64::from(run.decoy_passed),
                    i64::from(run.decoy_total),
                    run.median_tok_s_hundredths.map(i64::from),
                    run.peak_rss_mib.map(i64::from),
                    run.brier_bp.map(i64::from),
                    run.ece_bp.map(i64::from),
                    run.macro_f1_bp.map(i64::from),
                    run.measured_on.to_string(),
                    run.imported_at.get(),
                ],
            )
            .map_err(db("save an eval run"))?;
            Ok(())
        })
    }

    pub fn eval_runs(&self) -> PortResult<Vec<StoredEvalRun>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT run_id, fixture_id, dataset_kind, mode, requirements_scored, confident_wrong_met,
                            decoy_passed, decoy_total, median_tok_s_hundredths, peak_rss_mib,
                            brier_bp, ece_bp, macro_f1_bp, measured_on, imported_at
                     FROM eval_run_ledger ORDER BY measured_on DESC, imported_at DESC",
                )
                .map_err(db("read eval runs"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, Option<i64>>(8)?,
                        row.get::<_, Option<i64>>(9)?,
                        row.get::<_, Option<i64>>(10)?,
                        row.get::<_, Option<i64>>(11)?,
                        row.get::<_, Option<i64>>(12)?,
                        row.get::<_, String>(13)?,
                        row.get::<_, i64>(14)?,
                    ))
                })
                .map_err(db("read eval runs"))?;
            let mut out = Vec::new();
            for row in rows {
                let (
                    run_id,
                    fixture_id,
                    dataset_kind,
                    mode,
                    reqs,
                    cwm,
                    dp,
                    dt,
                    tok_s,
                    rss,
                    brier,
                    ece,
                    f1,
                    measured,
                    imported,
                ) = row.map_err(db("read an eval run"))?;
                out.push(StoredEvalRun {
                    run_id: run_id.parse().map_err(|_| corrupt("run_id"))?,
                    fixture_id,
                    dataset_kind,
                    mode,
                    requirements_scored: u32_of(reqs, "requirements_scored")?,
                    confident_wrong_met: u32_of(cwm, "confident_wrong_met")?,
                    decoy_passed: u32_of(dp, "decoy_passed")?,
                    decoy_total: u32_of(dt, "decoy_total")?,
                    median_tok_s_hundredths: tok_s.map(|v| u32_of(v, "median_tok_s_hundredths")).transpose()?,
                    peak_rss_mib: rss.map(|v| u32_of(v, "peak_rss_mib")).transpose()?,
                    brier_bp: brier.map(|v| u16_of(v, "brier_bp")).transpose()?,
                    ece_bp: ece.map(|v| u16_of(v, "ece_bp")).transpose()?,
                    macro_f1_bp: f1.map(|v| u16_of(v, "macro_f1_bp")).transpose()?,
                    measured_on: measured.parse().map_err(|_| corrupt("measured_on"))?,
                    imported_at: UtcMillis::new(imported).map_err(|_| corrupt("imported_at"))?,
                });
            }
            Ok(out)
        })
    }

    pub fn dept_roi_rollups(&self) -> PortResult<Vec<DeptRoiRollup>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT quarter, department, tender_count, useful_known, useful_forgotten, not_useful
                     FROM dept_roi_rollup ORDER BY quarter DESC, department ASC",
                )
                .map_err(db("read dept roi rollups"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                })
                .map_err(db("read dept roi rollups"))?;
            let mut out = Vec::new();
            for row in rows {
                let (quarter, department, tenders, known, forgotten, not_useful) =
                    row.map_err(db("read a dept roi rollup"))?;
                out.push(DeptRoiRollup {
                    quarter,
                    department,
                    tender_count: u32_of(tenders, "tender_count")?,
                    useful_known: u32_of(known, "useful_known")?,
                    useful_forgotten: u32_of(forgotten, "useful_forgotten")?,
                    not_useful: u32_of(not_useful, "not_useful")?,
                });
            }
            Ok(out)
        })
    }

    /// Appends one zero-prose `OTel` `GenAI` (`gen_ai.*`) runtime event and prunes the ring buffer.
    pub fn record_ai_telemetry(&self, event: &AiTelemetryEvent) -> PortResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO ai_telemetry_ring (
                    ts, operation_name, model_name, input_tokens, output_tokens,
                    duration_ms, ttft_ms, error_type, rss_mib
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    event.ts.get(),
                    event.operation_name,
                    event.model_name,
                    i64::from(event.input_tokens),
                    i64::from(event.output_tokens),
                    i64::from(event.duration_ms),
                    event.ttft_ms.map(i64::from),
                    event.error_type,
                    event.rss_mib.map(i64::from),
                ],
            )
            .map_err(db("record ai telemetry"))?;
            conn.execute(
                "DELETE FROM ai_telemetry_ring
                 WHERE seq NOT IN (SELECT seq FROM ai_telemetry_ring ORDER BY seq DESC LIMIT ?1)",
                [MAX_AI_TELEMETRY_ROWS],
            )
            .map_err(db("prune ai telemetry ring"))?;
            Ok(())
        })
    }

    pub fn ai_telemetry_summary(&self) -> PortResult<Vec<AiModelTelemetrySummary>> {
        type Key = (String, String);
        struct Acc {
            invocations: u32,
            errors: u32,
            durations: Vec<u32>,
            tok_s_hundredths: Vec<u32>,
            peak_rss: Option<u32>,
            input_tokens: u64,
            output_tokens: u64,
        }
        self.with_read_conn(|conn| {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT model_name, operation_name, input_tokens, output_tokens, duration_ms, error_type, rss_mib
                     FROM ai_telemetry_ring ORDER BY seq ASC",
                )
                .map_err(db("read ai telemetry ring"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                    ))
                })
                .map_err(db("read ai telemetry ring"))?;
            let mut grouped: BTreeMap<Key, Acc> = BTreeMap::new();
            for row in rows {
                let (model, op, in_tok, out_tok, dur_ms, err, rss) = row.map_err(db("read ai telemetry row"))?;
                let dur = u32_of(dur_ms, "duration_ms")?;
                let in_u = u64::try_from(in_tok).map_err(|_| corrupt("input_tokens"))?;
                let out_u = u64::try_from(out_tok).map_err(|_| corrupt("output_tokens"))?;
                let rss_u = rss.map(|v| u32_of(v, "rss_mib")).transpose()?;
                let entry = grouped.entry((model, op)).or_insert_with(|| Acc {
                    invocations: 0,
                    errors: 0,
                    durations: Vec::new(),
                    tok_s_hundredths: Vec::new(),
                    peak_rss: None,
                    input_tokens: 0,
                    output_tokens: 0,
                });
                entry.invocations = entry.invocations.saturating_add(1);
                if err.is_some() {
                    entry.errors = entry.errors.saturating_add(1);
                }
                entry.durations.push(dur);
                if out_u > 0 && dur > 0 {
                    let hundredths = out_u.saturating_mul(100_000) / u64::from(dur);
                    entry.tok_s_hundredths.push(u32::try_from(hundredths).unwrap_or(u32::MAX));
                }
                if let Some(r) = rss_u {
                    entry.peak_rss = Some(entry.peak_rss.map_or(r, |cur| cur.max(r)));
                }
                entry.input_tokens = entry.input_tokens.saturating_add(in_u);
                entry.output_tokens = entry.output_tokens.saturating_add(out_u);
            }
            let mut out = Vec::with_capacity(grouped.len());
            for ((model_name, operation_name), mut acc) in grouped {
                acc.durations.sort_unstable();
                acc.tok_s_hundredths.sort_unstable();
                let median_tok_s =
                    (!acc.tok_s_hundredths.is_empty()).then(|| percentile_u32(&acc.tok_s_hundredths, 50, 100));
                out.push(AiModelTelemetrySummary {
                    model_name,
                    operation_name,
                    invocations: acc.invocations,
                    errors: acc.errors,
                    p50_duration_ms: percentile_u32(&acc.durations, 50, 100),
                    p95_duration_ms: percentile_u32(&acc.durations, 95, 100),
                    median_tok_s_hundredths: median_tok_s,
                    peak_rss_mib: acc.peak_rss,
                    total_input_tokens: acc.input_tokens,
                    total_output_tokens: acc.output_tokens,
                });
            }
            Ok(out)
        })
    }

    /// Aggregates operational analytics across `reminder_log`, `suggestion`, `suggestion_source`,
    /// `requirement`, `deadline_change`, `tender_document`, `external_send_log`, and `job`.
    pub fn operational_analytics(&self, tender_id: WorkpackId) -> PortResult<OperationalAnalytics> {
        let tid = tender_id.to_string();
        self.with_read_conn(|conn| {
            let reminder_sla = load_reminder_sla(conn, &tid)?;
            let (polish_roi, automation_hygiene) = load_polish_and_hygiene(conn, &tid)?;
            let jobs = load_job_summary(conn)?;
            let external_sends_by_provider = load_external_sends(conn)?;
            let deadline_change_count = u32_of(
                conn.query_row("SELECT count(*) FROM deadline_change WHERE tender_id = ?1", [&tid], |r| r.get(0))
                    .map_err(db("count deadline changes"))?,
                "deadline_change_count",
            )?;
            let addendum_count = u32_of(
                conn.query_row(
                    "SELECT count(*) FROM tender_document WHERE tender_id = ?1 AND kind = 'addendum'",
                    [&tid],
                    |r| r.get(0),
                )
                .map_err(db("count addenda"))?,
                "addendum_count",
            )?;
            Ok(OperationalAnalytics {
                reminder_sla,
                polish_roi,
                automation_hygiene,
                jobs,
                external_sends_by_provider,
                deadline_change_count,
                addendum_count,
            })
        })
    }
}

fn load_reminder_sla(conn: &rusqlite::Connection, tid: &str) -> PortResult<ReminderSlaSummary> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT COALESCE(rl.route, n.channel),
                    COUNT(*),
                    SUM(CASE WHEN rl.error IS NULL AND (rl.delivered_at IS NOT NULL OR rl.sent_at IS NOT NULL) THEN 1 ELSE 0 END),
                    SUM(CASE WHEN rl.error IS NULL AND rl.late != 0 AND (rl.delivered_at IS NOT NULL OR rl.sent_at IS NOT NULL) THEN 1 ELSE 0 END),
                    SUM(CASE WHEN rl.error IS NOT NULL THEN 1 ELSE 0 END),
                    SUM(CASE WHEN rl.error IS NULL AND rl.late = 0 AND (rl.delivered_at IS NOT NULL OR rl.sent_at IS NOT NULL) THEN 1 ELSE 0 END)
             FROM reminder_log rl
             JOIN notification n ON n.notification_id = rl.notification_id
             WHERE n.tender_id = ?1
             GROUP BY COALESCE(rl.route, n.channel)
             ORDER BY 1 ASC",
        )
        .map_err(db("aggregate reminder sla"))?;
    let rows = stmt
        .query_map([tid], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(db("aggregate reminder sla"))?;
    let mut summary = ReminderSlaSummary::default();
    for row in rows {
        let (route, attempts, delivered, late, failed, on_time) = row.map_err(db("read reminder sla row"))?;
        let attempts_u = u32_of(attempts, "attempts")?;
        let delivered_u = u32_of(delivered, "delivered")?;
        let late_u = u32_of(late, "late")?;
        let failed_u = u32_of(failed, "failed")?;
        let on_time_u = u32_of(on_time, "on_time")?;
        summary.total_attempts = summary.total_attempts.saturating_add(attempts_u);
        summary.late_deliveries = summary.late_deliveries.saturating_add(late_u);
        summary.failed_attempts = summary.failed_attempts.saturating_add(failed_u);
        summary.delivered_on_time = summary.delivered_on_time.saturating_add(on_time_u);
        summary.channels.push(ChannelDeliveryMetric {
            route,
            attempts: attempts_u,
            delivered: delivered_u,
            late: late_u,
            failed: failed_u,
        });
    }
    Ok(summary)
}

fn tally_suggestion_checks(roi: &mut PolishRoiSummary, checks_json: &str) {
    if let Ok(checks) = serde_json::from_str::<kotev_domain::suggestion::Checks>(checks_json) {
        roi.freshness_failures = roi.freshness_failures.saturating_add(u32::from(!checks.freshness));
        roi.confidentiality_failures = roi.confidentiality_failures.saturating_add(u32::from(!checks.confidentiality));
        roi.consistency_failures = roi.consistency_failures.saturating_add(u32::from(!checks.consistency));
        roi.coverage_failures = roi.coverage_failures.saturating_add(u32::from(!checks.coverage));
    }
}

fn load_polish_and_hygiene(
    conn: &rusqlite::Connection,
    tid: &str,
) -> PortResult<(PolishRoiSummary, AutomationHygieneSummary)> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT decision, checks, proposed_at, decided_at
             FROM suggestion WHERE tender_id = ?1
             ORDER BY COALESCE(decided_at, 0) ASC, suggestion_id ASC",
        )
        .map_err(db("aggregate polish roi"))?;
    let rows = stmt
        .query_map([tid], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })
        .map_err(db("aggregate polish roi"))?;
    let mut roi = PolishRoiSummary::default();
    let mut hygiene = AutomationHygieneSummary::default();
    let mut prev_accept_at: Option<i64> = None;
    let mut current_streak: u32 = 0;
    let mut review_latencies: Vec<u32> = Vec::new();
    for row in rows {
        let (decision, checks_json, proposed_at, decided_at) = row.map_err(db("read suggestion analytics row"))?;
        tally_suggestion_checks(&mut roi, &checks_json);
        match decision.as_str() {
            "proposed" => roi.proposed = roi.proposed.saturating_add(1),
            "rejected" => {
                roi.rejected = roi.rejected.saturating_add(1);
                current_streak = 0;
                prev_accept_at = None;
                if let (Some(p), Some(d)) = (proposed_at, decided_at)
                    && d >= p
                {
                    review_latencies.push(u32::try_from(d - p).unwrap_or(u32::MAX));
                }
            }
            "accepted" => {
                roi.accepted = roi.accepted.saturating_add(1);
                let mut rapid = false;
                if let Some(d) = decided_at {
                    if let Some(p) = proposed_at
                        && d >= p
                    {
                        let delta = d - p;
                        review_latencies.push(u32::try_from(delta).unwrap_or(u32::MAX));
                        rapid |= delta < RAPID_ACCEPT_THRESHOLD_MS;
                    }
                    if let Some(prev) = prev_accept_at
                        && d >= prev
                    {
                        rapid |= d - prev < RAPID_ACCEPT_THRESHOLD_MS;
                    }
                    prev_accept_at = Some(d);
                }
                if rapid {
                    hygiene.rapid_accept_count = hygiene.rapid_accept_count.saturating_add(1);
                    current_streak = current_streak.saturating_add(1);
                    hygiene.max_rapid_accept_streak = hygiene.max_rapid_accept_streak.max(current_streak);
                } else {
                    current_streak = 0;
                }
            }
            _ => {}
        }
    }
    roi.stale_source_count = u32_of(
        conn.query_row(
            "SELECT count(*) FROM suggestion_source ss
             JOIN suggestion s ON s.suggestion_id = ss.suggestion_id
             WHERE s.tender_id = ?1 AND ss.stale != 0",
            [tid],
            |r| r.get(0),
        )
        .map_err(db("count stale suggestion sources"))?,
        "stale_source_count",
    )?;
    if !review_latencies.is_empty() {
        review_latencies.sort_unstable();
        hygiene.median_review_ms = Some(percentile_u32(&review_latencies, 50, 100));
    }
    let (overrides, live_reqs): (i64, i64) = conn
        .query_row(
            "SELECT SUM(CASE WHEN override_reason IS NOT NULL THEN 1 ELSE 0 END), COUNT(*)
             FROM requirement WHERE tender_id = ?1 AND superseded IS NULL",
            [tid],
            |r| Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), r.get::<_, i64>(1)?)),
        )
        .map_err(db("count requirement overrides"))?;
    hygiene.override_count = u32_of(overrides, "override_count")?;
    hygiene.live_requirement_count = u32_of(live_reqs, "live_requirement_count")?;
    Ok((roi, hygiene))
}

fn load_job_summary(conn: &rusqlite::Connection) -> PortResult<JobQueueSummary> {
    let mut stmt =
        conn.prepare_cached("SELECT status, COUNT(*) FROM job GROUP BY status").map_err(db("aggregate job queue"))?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
        .map_err(db("aggregate job queue"))?;
    let mut summary = JobQueueSummary::default();
    for row in rows {
        let (status, count) = row.map_err(db("read job queue count"))?;
        let n = u32_of(count, "job_count")?;
        match status.as_str() {
            "queued" => summary.queued = n,
            "running" => summary.running = n,
            "done" => summary.done = n,
            "failed" => summary.failed = n,
            _ => {}
        }
    }
    Ok(summary)
}

fn load_external_sends(conn: &rusqlite::Connection) -> PortResult<BTreeMap<String, u32>> {
    let mut stmt = conn
        .prepare_cached("SELECT provider, COUNT(*) FROM external_send_log GROUP BY provider ORDER BY provider ASC")
        .map_err(db("aggregate external sends"))?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
        .map_err(db("aggregate external sends"))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (provider, count) = row.map_err(db("read external send count"))?;
        out.insert(provider, u32_of(count, "external_send_count")?);
    }
    Ok(out)
}
