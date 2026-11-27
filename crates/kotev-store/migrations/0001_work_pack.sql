-- Work Pack tables: the local copy of each event log, the upload outbox, and the read models
-- rebuilt from the events. docs/architecture/data-model.md explains each deviation from the
-- specification's DDL.

-- ===== Event store and outbox =====

CREATE TABLE sync_event (
    seq          INTEGER PRIMARY KEY,                 -- arrival order on this PC
    event_id     TEXT NOT NULL UNIQUE,
    workpack_id  TEXT NOT NULL,
    device_id    TEXT NOT NULL,
    hlc          TEXT NOT NULL,
    event_type   TEXT NOT NULL,
    event        TEXT NOT NULL CHECK (json_valid(event))   -- the RecordedEvent
) STRICT;
CREATE INDEX sync_event_by_workpack ON sync_event(workpack_id);

-- Events written on this PC and not yet confirmed uploaded.
CREATE TABLE outbox (
    seq       INTEGER PRIMARY KEY,
    event_id  TEXT NOT NULL UNIQUE REFERENCES sync_event(event_id) ON DELETE CASCADE
) STRICT;

-- ===== Read models, rebuilt from the events =====

CREATE TABLE tender (
    tender_id          TEXT PRIMARY KEY,
    workpack_id        TEXT NOT NULL UNIQUE,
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
    outcome            TEXT CHECK (outcome IN ('won','lost','withdrawn','no_decision')),
    round_in_progress  INTEGER CHECK (round_in_progress >= 1),
    round_imported_at  INTEGER,
    submitted_at       INTEGER,
    closed_at          INTEGER,
    retention_until    INTEGER,
    shredded_at        INTEGER,
    key_epoch          INTEGER NOT NULL CHECK (key_epoch >= 1),
    created_at         INTEGER NOT NULL,
    -- C-06. A draft the Authority withdraws closes without ever having a deadline.
    CHECK (status IN ('draft','closed','shredded')
           OR (deadline_at IS NOT NULL AND tz_name IS NOT NULL
               AND submission_method IS NOT NULL AND confirmed_at IS NOT NULL)),
    CHECK ((round_in_progress IS NULL) = (round_imported_at IS NULL))
) STRICT;

-- PCs a key rotation removed from the Work Pack. Their later events are refused.
CREATE TABLE removed_device (
    tender_id  TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    device_id  TEXT NOT NULL,
    PRIMARY KEY (tender_id, device_id)
) STRICT;

CREATE TABLE tender_document (
    doc_id       TEXT PRIMARY KEY,
    tender_id    TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    file_name    TEXT NOT NULL,                       -- a file of the tender pack, never a local path
    sha256       TEXT NOT NULL,
    pages        INTEGER CHECK (pages >= 0),
    kind         TEXT NOT NULL CHECK (kind IN ('main','annex','addendum')),
    addendum_no  INTEGER CHECK ((kind = 'addendum') = (addendum_no IS NOT NULL)),
    readability  TEXT NOT NULL CHECK (json_valid(readability)),   -- FR-80
    received_at  INTEGER NOT NULL,
    UNIQUE (tender_id, sha256)
) STRICT;

CREATE TABLE deadline_change (                        -- C-18
    change_id        TEXT PRIMARY KEY,
    tender_id        TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    old_deadline_at  INTEGER NOT NULL,
    old_tz_name      TEXT NOT NULL,
    new_deadline_at  INTEGER NOT NULL,
    new_tz_name      TEXT NOT NULL,
    source_doc_id    TEXT REFERENCES tender_document(doc_id),
    changed_by       TEXT NOT NULL,
    changed_at       INTEGER NOT NULL
) STRICT;

CREATE TABLE section (
    section_id    TEXT PRIMARY KEY,
    tender_id     TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    department    TEXT NOT NULL CHECK (department IN
                      ('qa_qc','hse','finance','core_technical','legal_hr_national_content')),
    owner_key_id  TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN
                      ('not_started','drafting','published','with_authority','reviewed')),
    UNIQUE (tender_id, department)
) STRICT;

CREATE TABLE section_version (                        -- C-07: insert-only
    version_id         TEXT PRIMARY KEY,
    section_id         TEXT NOT NULL REFERENCES section(section_id) ON DELETE CASCADE,
    seq                INTEGER NOT NULL CHECK (seq >= 1),
    author_key_id      TEXT NOT NULL,
    object_uri         TEXT NOT NULL,                 -- ObjectName::section_version(version_id)
    sha256             TEXT NOT NULL,
    parent_version_id  TEXT REFERENCES section_version(version_id),
    created_at         INTEGER NOT NULL,
    UNIQUE (section_id, seq)                          -- C-08
) STRICT;

CREATE TABLE requirement (
    req_id              TEXT PRIMARY KEY,
    tender_id           TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    doc_id              TEXT NOT NULL REFERENCES tender_document(doc_id),
    section_id          TEXT NOT NULL REFERENCES section(section_id),
    clause_ref          TEXT,
    page                INTEGER NOT NULL CHECK (page >= 1),               -- C-03
    quote               TEXT NOT NULL,
    kind                TEXT NOT NULL CHECK (kind IN ('requirement','returnable_document','format_rule')),
    mandatory           INTEGER NOT NULL CHECK (mandatory IN (0,1)),
    pass_fail           INTEGER NOT NULL CHECK (pass_fail IN (0,1)),
    condition           TEXT,
    weight_thousandths  INTEGER NOT NULL CHECK (weight_thousandths > 0),  -- C-05
    confidence          TEXT CHECK (confidence IN ('high','medium','low')),
    status              TEXT NOT NULL CHECK (status IN
                            ('extracted','assigned','in_progress','met','partly_met','not_met','not_found')),
    override_reason     TEXT,
    superseded          TEXT CHECK (superseded IN ('replaced','withdrawn')),    -- C-16
    superseded_by       TEXT REFERENCES requirement(req_id),
    extracted_at        INTEGER NOT NULL,
    CHECK ((superseded IS 'replaced') = (superseded_by IS NOT NULL))
) STRICT;
CREATE INDEX req_by_section ON requirement(section_id, status);

-- Other sections that can read a requirement that fits two departments (UC-01).
CREATE TABLE requirement_share (
    req_id      TEXT NOT NULL REFERENCES requirement(req_id) ON DELETE CASCADE,
    section_id  TEXT NOT NULL REFERENCES section(section_id) ON DELETE CASCADE,
    PRIMARY KEY (req_id, section_id)
) STRICT;

-- Evidence belongs to a requirement. `ord` keeps the order the manifest gave.
CREATE TABLE evidence_link (
    req_id        TEXT NOT NULL REFERENCES requirement(req_id) ON DELETE CASCADE,
    ord           INTEGER NOT NULL CHECK (ord >= 0),
    evidence_id   TEXT NOT NULL,
    form          TEXT NOT NULL CHECK (form IN ('extract','whole_file')),    -- FR-85
    content_hash  TEXT NOT NULL,                                             -- never a path (C-19)
    doc_date      TEXT,
    expires_on    TEXT,
    PRIMARY KEY (req_id, ord)
) STRICT;

CREATE TABLE missing_item (
    item_id            TEXT PRIMARY KEY,
    req_id             TEXT NOT NULL REFERENCES requirement(req_id) ON DELETE CASCADE,
    brief              TEXT NOT NULL,
    required_format    TEXT,
    standard_ref       TEXT,
    source_hint        TEXT,
    owner_key_id       TEXT NOT NULL,
    due_date           TEXT,
    status             TEXT NOT NULL CHECK (status IN ('open','requested','resolved','waived')),
    resolved_at        INTEGER,
    resolved_evidence  TEXT CHECK (json_valid(resolved_evidence)),
    waived_reason      TEXT,
    waived_by          TEXT,
    CHECK ((status = 'resolved') = (resolved_at IS NOT NULL AND resolved_evidence IS NOT NULL)),
    CHECK ((status = 'waived') = (waived_reason IS NOT NULL AND waived_by IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX one_open_missing ON missing_item(req_id)
    WHERE status IN ('open','requested');                                    -- C-17

CREATE TABLE milestone (
    milestone_id  TEXT PRIMARY KEY,
    tender_id     TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    due_at        INTEGER NOT NULL,
    channels      TEXT NOT NULL CHECK (json_valid(channels))
) STRICT;

CREATE TABLE approval (
    approval_id        TEXT PRIMARY KEY,
    tender_id          TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    round              INTEGER NOT NULL CHECK (round >= 1),
    approved_by        TEXT NOT NULL,
    imported_at        INTEGER NOT NULL,
    approved_at        INTEGER NOT NULL,
    change_count       INTEGER NOT NULL CHECK (change_count >= 0),
    acknowledged_gaps  TEXT NOT NULL CHECK (json_valid(acknowledged_gaps)),
    outputs            TEXT NOT NULL CHECK (json_valid(outputs)),
    UNIQUE (tender_id, round)
) STRICT;

CREATE TABLE review_decision (
    approval_id  TEXT NOT NULL REFERENCES approval(approval_id) ON DELETE CASCADE,
    section_id   TEXT NOT NULL REFERENCES section(section_id) ON DELETE CASCADE,
    decision     TEXT NOT NULL CHECK (decision IN ('accepted','rejected','corrected')),
    PRIMARY KEY (approval_id, section_id)
) STRICT;

-- Each requirement's current score, as the last commit computed it (FR-42).
CREATE TABLE readiness_line (
    section_id          TEXT NOT NULL REFERENCES section(section_id) ON DELETE CASCADE,
    req_id              TEXT NOT NULL REFERENCES requirement(req_id) ON DELETE CASCADE,
    weight_thousandths  INTEGER NOT NULL CHECK (weight_thousandths > 0),     -- C-05
    score               REAL NOT NULL CHECK (score IN (0, 0.5, 1)),          -- C-05
    reason              TEXT NOT NULL CHECK (reason IN
                            ('met_with_evidence','met_by_authority_reason','met_but_evidence_expired',
                             'met_without_evidence','partly_met','not_met','not_found','not_answered_yet')),
    blocks_gate         INTEGER NOT NULL CHECK (blocks_gate IN (0,1)),
    PRIMARY KEY (section_id, req_id)
) STRICT;

-- The readiness trend: a row per section each time its score, band or gate changes.
-- Computed on this PC, so it is history rather than a projection of the events.
CREATE TABLE readiness_snapshot (
    snapshot_id  INTEGER PRIMARY KEY,
    section_id   TEXT NOT NULL REFERENCES section(section_id) ON DELETE CASCADE,
    score_bp     INTEGER NOT NULL CHECK (score_bp BETWEEN 0 AND 10000),
    band         TEXT NOT NULL CHECK (band IN ('go','intermediate','no_go')),
    gate_open    INTEGER NOT NULL CHECK (gate_open >= 0),
    computed_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX snapshot_by_section ON readiness_snapshot(section_id, snapshot_id);

-- ===== Triggers =====

CREATE TRIGGER t01_version_no_update BEFORE UPDATE ON section_version
BEGIN SELECT RAISE(ABORT, 'T-01: section_version is immutable'); END;

CREATE TRIGGER t01_event_no_update BEFORE UPDATE ON sync_event
BEGIN SELECT RAISE(ABORT, 'T-01: sync_event is immutable'); END;

-- An event leaves the store only with its shredded tender (C-15).
CREATE TRIGGER t01_event_no_delete BEFORE DELETE ON sync_event
WHEN NOT EXISTS (SELECT 1 FROM tender t WHERE t.workpack_id = OLD.workpack_id AND t.status = 'shredded')
BEGIN SELECT RAISE(ABORT, 'T-01: sync_event is immutable'); END;

CREATE TRIGGER t03_met_needs_evidence BEFORE UPDATE OF status ON requirement
WHEN NEW.status = 'met' AND NEW.override_reason IS NULL
  AND NOT EXISTS (SELECT 1 FROM evidence_link e WHERE e.req_id = NEW.req_id)
BEGIN SELECT RAISE(ABORT, 'T-03: met requires evidence or a logged override'); END;

CREATE TRIGGER t04_open_needs_deadline BEFORE UPDATE OF status ON tender
WHEN NEW.status = 'open'
  AND (NEW.deadline_at IS NULL OR NEW.tz_name IS NULL
       OR NEW.submission_method IS NULL OR NEW.confirmed_at IS NULL)
BEGIN SELECT RAISE(ABORT, 'T-04: open requires a confirmed deadline'); END;

CREATE TRIGGER t07_superseded_readonly BEFORE UPDATE ON requirement
WHEN OLD.superseded IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'T-07: superseded requirements are read-only'); END;
