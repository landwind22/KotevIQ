CREATE TEMP TABLE kept_tender AS SELECT * FROM tender;

DROP TABLE tender;

CREATE TABLE tender (
    tender_id          TEXT PRIMARY KEY,
    org_id             TEXT NOT NULL,
    title              TEXT NOT NULL,
    buyer              TEXT,
    reference_no       TEXT,
    jurisdiction       TEXT,
    submission_method  TEXT,
    deadline_at        INTEGER,
    tz_name            TEXT,
    status             TEXT NOT NULL CHECK (status IN
                           ('draft','open','with_authority','approved','submitted','closed','shredded')),
    critical           INTEGER NOT NULL CHECK (critical IN (0,1)),
    confirmed_by       TEXT,
    confirmed_at       INTEGER,
    outcome            TEXT CHECK (outcome IN ('won','lost','withdrawn','no_bid','no_decision')),
    round_in_progress  INTEGER CHECK (round_in_progress >= 1),
    round_imported_at  INTEGER,
    submitted_at       INTEGER,
    closed_at          INTEGER,
    retention_until    INTEGER,
    shredded_at        INTEGER,
    key_epoch          INTEGER NOT NULL CHECK (key_epoch >= 1),
    created_at         INTEGER NOT NULL,
    CHECK (status IN ('draft','closed','shredded')
           OR (deadline_at IS NOT NULL AND tz_name IS NOT NULL
               AND submission_method IS NOT NULL AND confirmed_at IS NOT NULL)),
    CHECK ((round_in_progress IS NULL) = (round_imported_at IS NULL))
) STRICT;

INSERT INTO tender (
    tender_id, org_id, title, buyer, reference_no, jurisdiction, submission_method,
    deadline_at, tz_name, status, critical, confirmed_by, confirmed_at, outcome,
    round_in_progress, round_imported_at, submitted_at, closed_at, retention_until,
    shredded_at, key_epoch, created_at
)
SELECT
    tender_id, org_id, title, buyer, reference_no, jurisdiction, submission_method,
    deadline_at, tz_name, status, critical, confirmed_by, confirmed_at, outcome,
    round_in_progress, round_imported_at, submitted_at, closed_at, retention_until,
    shredded_at, key_epoch, created_at
FROM kept_tender;

DROP TABLE kept_tender;

CREATE TRIGGER t04_open_needs_deadline BEFORE UPDATE OF status ON tender
WHEN NEW.status = 'open'
  AND (NEW.deadline_at IS NULL OR NEW.tz_name IS NULL
       OR NEW.submission_method IS NULL OR NEW.confirmed_at IS NULL)
BEGIN SELECT RAISE(ABORT, 'T-04: open requires a confirmed deadline'); END;

ALTER TABLE success_log ADD COLUMN buyer TEXT;
ALTER TABLE success_log ADD COLUMN jurisdiction TEXT;
ALTER TABLE success_log ADD COLUMN contract_value_band TEXT;
ALTER TABLE success_log ADD COLUMN currency TEXT;
ALTER TABLE success_log ADD COLUMN loss_reason_code TEXT;
ALTER TABLE success_log ADD COLUMN addendum_count INTEGER NOT NULL DEFAULT 0 CHECK (addendum_count >= 0);
ALTER TABLE success_log ADD COLUMN deadline_revision_count INTEGER NOT NULL DEFAULT 0 CHECK (deadline_revision_count >= 0);
ALTER TABLE success_log ADD COLUMN override_count INTEGER NOT NULL DEFAULT 0 CHECK (override_count >= 0);
ALTER TABLE success_log ADD COLUMN gate_blocks_at_submit INTEGER NOT NULL DEFAULT 0 CHECK (gate_blocks_at_submit >= 0);
ALTER TABLE success_log ADD COLUMN dept_scores_json TEXT CHECK (dept_scores_json IS NULL OR json_valid(dept_scores_json));

ALTER TABLE suggestion ADD COLUMN proposed_at INTEGER;

CREATE TABLE tender_readiness_snapshot (
    snapshot_id  INTEGER PRIMARY KEY,
    tender_id    TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    score_bp     INTEGER NOT NULL CHECK (score_bp BETWEEN 0 AND 10000),
    band         TEXT NOT NULL CHECK (band IN ('go','intermediate','no_go')),
    blocked      INTEGER NOT NULL CHECK (blocked IN (0,1)),
    computed_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX idx_tender_readiness_snapshot ON tender_readiness_snapshot(tender_id, snapshot_id);

CREATE TABLE tender_analytics_stamp (
    tender_id                   TEXT PRIMARY KEY REFERENCES tender(tender_id) ON DELETE CASCADE,
    first_go_at                 INTEGER,
    submitted_score_bps         INTEGER CHECK (submitted_score_bps IS NULL OR (submitted_score_bps BETWEEN 0 AND 10000)),
    submitted_gate_blocks       INTEGER NOT NULL DEFAULT 0 CHECK (submitted_gate_blocks >= 0),
    submitted_dept_scores_json  TEXT CHECK (submitted_dept_scores_json IS NULL OR json_valid(submitted_dept_scores_json))
) STRICT;

CREATE TABLE evaluator_scorecard (
    scorecard_id                  TEXT PRIMARY KEY,
    tender_label                  TEXT NOT NULL UNIQUE,
    rail_basis_points             INTEGER NOT NULL CHECK (rail_basis_points BETWEEN 0 AND 10000),
    rail_band                     TEXT NOT NULL CHECK (rail_band IN ('go','intermediate','no_go')),
    blind_evaluator_basis_points  INTEGER NOT NULL CHECK (blind_evaluator_basis_points BETWEEN 0 AND 10000),
    blind_evaluator_band          TEXT NOT NULL CHECK (blind_evaluator_band IN ('go','intermediate','no_go')),
    gates_matched                 INTEGER NOT NULL CHECK (gates_matched IN (0,1)),
    imported_at                   INTEGER NOT NULL
) STRICT;

CREATE TABLE eval_run_ledger (
    run_id                   TEXT PRIMARY KEY,
    fixture_id               TEXT NOT NULL,
    dataset_kind             TEXT NOT NULL CHECK (dataset_kind IN ('synthetic','pilot')),
    mode                     TEXT NOT NULL,
    requirements_scored      INTEGER NOT NULL CHECK (requirements_scored >= 0),
    confident_wrong_met      INTEGER NOT NULL CHECK (confident_wrong_met >= 0),
    decoy_passed             INTEGER NOT NULL CHECK (decoy_passed >= 0),
    decoy_total              INTEGER NOT NULL CHECK (decoy_total >= 0),
    median_tok_s_hundredths  INTEGER CHECK (median_tok_s_hundredths IS NULL OR median_tok_s_hundredths >= 0),
    peak_rss_mib             INTEGER CHECK (peak_rss_mib IS NULL OR peak_rss_mib >= 0),
    brier_bp                 INTEGER CHECK (brier_bp IS NULL OR (brier_bp BETWEEN 0 AND 10000)),
    ece_bp                   INTEGER CHECK (ece_bp IS NULL OR (ece_bp BETWEEN 0 AND 10000)),
    macro_f1_bp              INTEGER CHECK (macro_f1_bp IS NULL OR (macro_f1_bp BETWEEN 0 AND 10000)),
    measured_on              TEXT NOT NULL,
    imported_at              INTEGER NOT NULL
) STRICT;
CREATE INDEX idx_eval_run_ledger_measured ON eval_run_ledger(measured_on DESC, imported_at DESC);

CREATE TABLE ai_telemetry_ring (
    seq             INTEGER PRIMARY KEY,
    ts              INTEGER NOT NULL,
    operation_name  TEXT NOT NULL,
    model_name      TEXT NOT NULL,
    input_tokens    INTEGER NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    output_tokens   INTEGER NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    duration_ms     INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
    ttft_ms         INTEGER CHECK (ttft_ms IS NULL OR ttft_ms >= 0),
    error_type      TEXT,
    rss_mib         INTEGER CHECK (rss_mib IS NULL OR rss_mib >= 0)
) STRICT;
CREATE INDEX idx_ai_telemetry_ts ON ai_telemetry_ring(ts DESC);

CREATE TABLE audit_checkpoint (
    singleton      INTEGER PRIMARY KEY CHECK (singleton = 1),
    verified_seq   INTEGER NOT NULL CHECK (verified_seq >= 0),
    verified_hash  TEXT NOT NULL,
    verified_at    INTEGER NOT NULL
) STRICT;

CREATE TABLE dept_roi_rollup (
    quarter           TEXT NOT NULL,
    department        TEXT NOT NULL CHECK (department IN
                          ('qa_qc','hse','finance','core_technical','legal_hr_national_content')),
    tender_count      INTEGER NOT NULL DEFAULT 0 CHECK (tender_count >= 0),
    useful_known      INTEGER NOT NULL DEFAULT 0 CHECK (useful_known >= 0),
    useful_forgotten  INTEGER NOT NULL DEFAULT 0 CHECK (useful_forgotten >= 0),
    not_useful        INTEGER NOT NULL DEFAULT 0 CHECK (not_useful >= 0),
    PRIMARY KEY (quarter, department)
) STRICT;

CREATE INDEX idx_audit_event_ts ON audit_event(ts);
CREATE INDEX idx_notification_status_sched ON notification(tender_id, status, scheduled_at);
CREATE INDEX idx_reminder_log_route_late ON reminder_log(route, late);
CREATE INDEX idx_suggestion_decision_decided ON suggestion(tender_id, decision, decided_at);
