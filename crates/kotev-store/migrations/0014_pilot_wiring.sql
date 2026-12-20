ALTER TABLE reminder_log ADD COLUMN device_id TEXT;

CREATE TABLE success_log (
    tender_id       TEXT PRIMARY KEY,
    title           TEXT NOT NULL,
    outcome         TEXT NOT NULL CHECK (outcome IN ('won','lost','withdrawn','no_bid')),
    score_bps       INTEGER CHECK (score_bps IS NULL OR (score_bps BETWEEN 0 AND 10000)),
    debrief         TEXT NOT NULL DEFAULT '',
    pack_loaded_at  INTEGER,
    first_draft_at  INTEGER,
    go_reached_at   INTEGER,
    approved_at     INTEGER,
    submitted_at    INTEGER,
    baseline_hours  INTEGER NOT NULL DEFAULT 120 CHECK (baseline_hours >= 0),
    actual_hours    INTEGER NOT NULL DEFAULT 0 CHECK (actual_hours >= 0),
    recorded_at     INTEGER NOT NULL
) STRICT;

CREATE TABLE in_app_alert (
    alert_id         TEXT PRIMARY KEY,
    tender_id        TEXT,
    code             TEXT NOT NULL,
    recipient_key    TEXT,
    summary          TEXT NOT NULL,
    created_at       INTEGER NOT NULL,
    acknowledged_at  INTEGER,
    dedupe_key       TEXT NOT NULL UNIQUE
) STRICT;
CREATE INDEX in_app_alert_by_tender ON in_app_alert(tender_id, created_at DESC);

CREATE TABLE heritage_folder (
    folder_path  TEXT PRIMARY KEY,
    rule         TEXT NOT NULL CHECK (rule IN ('allow','exclude')),
    updated_at   INTEGER NOT NULL
) STRICT;

CREATE TABLE match_rating (
    rating_id    TEXT PRIMARY KEY,
    tender_id    TEXT NOT NULL,
    department   TEXT NOT NULL,
    file_id      TEXT NOT NULL,
    useful       INTEGER NOT NULL CHECK (useful IN (0,1)),
    forgotten    INTEGER NOT NULL CHECK (forgotten IN (0,1)),
    recorded_at  INTEGER NOT NULL,
    UNIQUE (tender_id, department, file_id)
) STRICT;
