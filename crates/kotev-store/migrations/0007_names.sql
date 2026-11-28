-- Names of content are hashes (events, Work Packs, section versions) and a tender's ID is its
-- Work Pack's ID. No key spans Work Packs any more: an author chooses every other ID of a
-- tender, so a decoy Work Pack holding the same ID must not keep a real one's row out. Each
-- table that holds tender data is keyed by its Work Pack first.
--
-- Events and the outbox are copied across. The read models are rebuilt from the events by the
-- next commit, so they come back empty, and so do the local rows that hang off them. Stores
-- written before this version hold events under the old names, which this build cannot read.

PRAGMA defer_foreign_keys = ON;

CREATE TEMP TABLE kept_event AS SELECT * FROM sync_event;
CREATE TEMP TABLE kept_outbox AS SELECT o.seq, e.workpack_id, o.event_id FROM outbox o JOIN sync_event e USING (event_id);
CREATE TEMP TABLE kept_section_file AS SELECT workpack_id, version_id, sealed, draft FROM section_file;
CREATE TEMP TABLE kept_tombstone AS SELECT workpack_id, shredded_at FROM shredded_work_pack;

DROP TABLE staged_trigger;
DROP TABLE reminder_log;
DROP TABLE notification;
DROP TABLE suggestion_source;
DROP TABLE suggestion;
DROP TABLE readiness_snapshot;
DROP TABLE readiness_line;
DROP TABLE review_decision;
DROP TABLE approval;
DROP TABLE milestone;
DROP TABLE missing_item;
DROP TABLE evidence_link;
DROP TABLE requirement_share;
DROP TABLE requirement;
DROP TABLE section_version;
DROP TABLE deadline_change;
DROP TABLE tender_document;
DROP TABLE section;
DROP TABLE removed_device;
DROP TABLE tender;
DROP TABLE outbox;
DROP TABLE sync_event;
DROP TABLE section_file;
DROP TABLE shredded_work_pack;

-- ===== Event store and outbox =====

CREATE TABLE sync_event (
    seq          INTEGER PRIMARY KEY,                 -- arrival order on this PC
    workpack_id  TEXT NOT NULL,
    event_id     TEXT NOT NULL,                       -- the hash of the event's content
    device_id    TEXT NOT NULL,
    hlc          TEXT NOT NULL,
    event_type   TEXT NOT NULL,
    event        TEXT NOT NULL CHECK (json_valid(event)),   -- the RecordedEvent
    UNIQUE (workpack_id, event_id)
) STRICT;

-- Events written on this PC and not yet confirmed uploaded.
CREATE TABLE outbox (
    seq          INTEGER PRIMARY KEY,
    workpack_id  TEXT NOT NULL,
    event_id     TEXT NOT NULL,
    UNIQUE (workpack_id, event_id),
    FOREIGN KEY (workpack_id, event_id) REFERENCES sync_event(workpack_id, event_id) ON DELETE CASCADE
) STRICT;

-- ===== Read models, rebuilt from the events =====

CREATE TABLE tender (
    tender_id          TEXT PRIMARY KEY,              -- the Work Pack ID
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
    tender_id    TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    doc_id       TEXT NOT NULL,
    file_name    TEXT NOT NULL,                       -- a file of the tender pack, never a local path
    sha256       TEXT NOT NULL,
    pages        INTEGER CHECK (pages >= 0),
    kind         TEXT NOT NULL CHECK (kind IN ('main','annex','addendum')),
    addendum_no  INTEGER CHECK ((kind = 'addendum') = (addendum_no IS NOT NULL)),
    readability  TEXT NOT NULL CHECK (json_valid(readability)),   -- FR-80
    received_at  INTEGER NOT NULL,
    PRIMARY KEY (tender_id, doc_id),
    UNIQUE (tender_id, sha256)
) STRICT;

CREATE TABLE deadline_change (                        -- C-18
    tender_id        TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    change_id        TEXT NOT NULL,
    old_deadline_at  INTEGER NOT NULL,
    old_tz_name      TEXT NOT NULL,
    new_deadline_at  INTEGER NOT NULL,
    new_tz_name      TEXT NOT NULL,
    source_doc_id    TEXT,
    changed_by       TEXT NOT NULL,
    changed_at       INTEGER NOT NULL,
    PRIMARY KEY (tender_id, change_id),
    FOREIGN KEY (tender_id, source_doc_id) REFERENCES tender_document(tender_id, doc_id)
) STRICT;

CREATE TABLE section (
    tender_id     TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    section_id    TEXT NOT NULL,
    department    TEXT NOT NULL CHECK (department IN
                      ('qa_qc','hse','finance','core_technical','legal_hr_national_content')),
    owner_key_id  TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN
                      ('not_started','drafting','published','with_authority','reviewed')),
    PRIMARY KEY (tender_id, section_id),
    UNIQUE (tender_id, department)
) STRICT;

CREATE TABLE section_version (                        -- C-07: insert-only
    tender_id          TEXT NOT NULL,
    version_id         TEXT NOT NULL,                 -- the hash of the sealed file
    section_id         TEXT NOT NULL,
    seq                INTEGER NOT NULL CHECK (seq >= 1),
    author_key_id      TEXT NOT NULL,
    object_uri         TEXT NOT NULL,                 -- ObjectName::section_version(version_id)
    parent_version_id  TEXT,
    created_at         INTEGER NOT NULL,
    PRIMARY KEY (tender_id, version_id),
    UNIQUE (tender_id, section_id, seq),              -- C-08
    FOREIGN KEY (tender_id, section_id) REFERENCES section(tender_id, section_id) ON DELETE CASCADE,
    FOREIGN KEY (tender_id, parent_version_id) REFERENCES section_version(tender_id, version_id)
) STRICT;

CREATE TABLE requirement (
    tender_id           TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    req_id              TEXT NOT NULL,
    doc_id              TEXT NOT NULL,
    section_id          TEXT NOT NULL,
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
    superseded_by       TEXT,
    extracted_at        INTEGER NOT NULL,
    PRIMARY KEY (tender_id, req_id),
    FOREIGN KEY (tender_id, doc_id) REFERENCES tender_document(tender_id, doc_id),
    FOREIGN KEY (tender_id, section_id) REFERENCES section(tender_id, section_id),
    FOREIGN KEY (tender_id, superseded_by) REFERENCES requirement(tender_id, req_id),
    CHECK ((superseded IS 'replaced') = (superseded_by IS NOT NULL))
) STRICT;
CREATE INDEX req_by_section ON requirement(tender_id, section_id, status);

-- Other sections that can read a requirement that fits two departments (UC-01).
CREATE TABLE requirement_share (
    tender_id   TEXT NOT NULL,
    req_id      TEXT NOT NULL,
    section_id  TEXT NOT NULL,
    PRIMARY KEY (tender_id, req_id, section_id),
    FOREIGN KEY (tender_id, req_id) REFERENCES requirement(tender_id, req_id) ON DELETE CASCADE,
    FOREIGN KEY (tender_id, section_id) REFERENCES section(tender_id, section_id) ON DELETE CASCADE
) STRICT;

-- Evidence belongs to a requirement. `ord` keeps the order the manifest gave.
CREATE TABLE evidence_link (
    tender_id     TEXT NOT NULL,
    req_id        TEXT NOT NULL,
    ord           INTEGER NOT NULL CHECK (ord >= 0),
    evidence_id   TEXT NOT NULL,
    form          TEXT NOT NULL CHECK (form IN ('extract','whole_file')),    -- FR-85
    content_hash  TEXT NOT NULL,                                             -- never a path (C-19)
    doc_date      TEXT,
    expires_on    TEXT,
    PRIMARY KEY (tender_id, req_id, ord),
    FOREIGN KEY (tender_id, req_id) REFERENCES requirement(tender_id, req_id) ON DELETE CASCADE
) STRICT;

CREATE TABLE missing_item (
    tender_id          TEXT NOT NULL,
    item_id            TEXT NOT NULL,
    req_id             TEXT NOT NULL,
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
    PRIMARY KEY (tender_id, item_id),
    FOREIGN KEY (tender_id, req_id) REFERENCES requirement(tender_id, req_id) ON DELETE CASCADE,
    CHECK ((status = 'resolved') = (resolved_at IS NOT NULL AND resolved_evidence IS NOT NULL)),
    CHECK ((status = 'waived') = (waived_reason IS NOT NULL AND waived_by IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX one_open_missing ON missing_item(tender_id, req_id)
    WHERE status IN ('open','requested');                                    -- C-17

CREATE TABLE milestone (
    tender_id     TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    milestone_id  TEXT NOT NULL,
    name          TEXT NOT NULL,
    due_at        INTEGER NOT NULL,
    channels      TEXT NOT NULL CHECK (json_valid(channels)),
    PRIMARY KEY (tender_id, milestone_id)
) STRICT;

CREATE TABLE approval (
    tender_id          TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    approval_id        TEXT NOT NULL,
    round              INTEGER NOT NULL CHECK (round >= 1),
    approved_by        TEXT NOT NULL,
    imported_at        INTEGER NOT NULL,
    approved_at        INTEGER NOT NULL,
    change_count       INTEGER NOT NULL CHECK (change_count >= 0),
    acknowledged_gaps  TEXT NOT NULL CHECK (json_valid(acknowledged_gaps)),
    outputs            TEXT NOT NULL CHECK (json_valid(outputs)),
    PRIMARY KEY (tender_id, approval_id),
    UNIQUE (tender_id, round)
) STRICT;

CREATE TABLE review_decision (
    tender_id    TEXT NOT NULL,
    approval_id  TEXT NOT NULL,
    section_id   TEXT NOT NULL,
    decision     TEXT NOT NULL CHECK (decision IN ('accepted','rejected','corrected')),
    PRIMARY KEY (tender_id, approval_id, section_id),
    FOREIGN KEY (tender_id, approval_id) REFERENCES approval(tender_id, approval_id) ON DELETE CASCADE,
    FOREIGN KEY (tender_id, section_id) REFERENCES section(tender_id, section_id) ON DELETE CASCADE
) STRICT;

-- Each requirement's current score, as the last commit computed it (FR-42).
CREATE TABLE readiness_line (
    tender_id           TEXT NOT NULL,
    section_id          TEXT NOT NULL,
    req_id              TEXT NOT NULL,
    weight_thousandths  INTEGER NOT NULL CHECK (weight_thousandths > 0),     -- C-05
    score               REAL NOT NULL CHECK (score IN (0, 0.5, 1)),          -- C-05
    reason              TEXT NOT NULL CHECK (reason IN
                            ('met_with_evidence','met_by_authority_reason','met_but_evidence_expired',
                             'met_without_evidence','partly_met','not_met','not_found','not_answered_yet')),
    blocks_gate         INTEGER NOT NULL CHECK (blocks_gate IN (0,1)),
    PRIMARY KEY (tender_id, section_id, req_id),
    FOREIGN KEY (tender_id, section_id) REFERENCES section(tender_id, section_id) ON DELETE CASCADE,
    FOREIGN KEY (tender_id, req_id) REFERENCES requirement(tender_id, req_id) ON DELETE CASCADE
) STRICT;

-- The readiness trend: a row per section each time its score, band or gate changes.
-- Computed on this PC, so it is history rather than a projection of the events.
CREATE TABLE readiness_snapshot (
    snapshot_id  INTEGER PRIMARY KEY,
    tender_id    TEXT NOT NULL,
    section_id   TEXT NOT NULL,
    score_bp     INTEGER NOT NULL CHECK (score_bp BETWEEN 0 AND 10000),
    band         TEXT NOT NULL CHECK (band IN ('go','intermediate','no_go')),
    gate_open    INTEGER NOT NULL CHECK (gate_open >= 0),
    computed_at  INTEGER NOT NULL,
    FOREIGN KEY (tender_id, section_id) REFERENCES section(tender_id, section_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX snapshot_by_section ON readiness_snapshot(tender_id, section_id, snapshot_id);

-- ===== Local rows that hang off a tender =====

-- Final Polish suggestions. Authority PC only, until Approve.
CREATE TABLE suggestion (
    suggestion_id  TEXT PRIMARY KEY,
    tender_id      TEXT NOT NULL,
    req_id         TEXT NOT NULL,
    round          INTEGER NOT NULL,
    text           TEXT NOT NULL,
    anchor         TEXT NOT NULL,
    origin         TEXT NOT NULL CHECK (origin IN ('own_record','external')),
    checks         TEXT NOT NULL,          -- JSON: freshness, confidentiality, consistency, coverage
    checks_passed  INTEGER NOT NULL CHECK (checks_passed IN (0,1)),
    decision       TEXT NOT NULL DEFAULT 'proposed' CHECK (decision IN ('proposed','accepted','rejected')),
    decided_at     INTEGER,
    FOREIGN KEY (tender_id, req_id) REFERENCES requirement(tender_id, req_id) ON DELETE CASCADE
) STRICT;

CREATE TABLE suggestion_source (
    suggestion_id  TEXT NOT NULL REFERENCES suggestion(suggestion_id) ON DELETE CASCADE,
    source_ref     TEXT NOT NULL,          -- local file_id or reference item
    page           INTEGER,
    doc_date       TEXT,
    stale          INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (suggestion_id, source_ref, page)
) STRICT;

-- Reminder rows as `kotev_deadline::schedule::tick` plans them (ADR-0028).
CREATE TABLE notification (
    notification_id  TEXT PRIMARY KEY,
    tender_id        TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    milestone_id     TEXT,
    code             TEXT NOT NULL CHECK ((code = 'N-03') = (milestone_id IS NOT NULL)),
    channel          TEXT NOT NULL CHECK (channel IN ('in_app','os','ics','email','push','sms')),
    recipient_key    TEXT NOT NULL,
    deadline_at      INTEGER NOT NULL,
    scheduled_at     INTEGER NOT NULL,
    generation       INTEGER NOT NULL CHECK (generation >= 0),
    status           TEXT NOT NULL DEFAULT 'scheduled' CHECK (status IN
                         ('scheduled','sent','delivered','failed','escalated','sending','cancelled')),
    claimed_at       INTEGER CHECK ((status = 'sending') = (claimed_at IS NOT NULL)),
    retry_at         INTEGER CHECK ((status = 'failed') = (retry_at IS NOT NULL)),
    dedupe_key       TEXT NOT NULL UNIQUE,
    FOREIGN KEY (tender_id, milestone_id) REFERENCES milestone(tender_id, milestone_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX notification_by_tender ON notification(tender_id);

CREATE TABLE reminder_log (
    attempt_id       TEXT PRIMARY KEY,
    notification_id  TEXT NOT NULL REFERENCES notification(notification_id) ON DELETE CASCADE,
    attempt_no       INTEGER NOT NULL,
    sent_at          INTEGER,
    delivered_at     INTEGER,
    late             INTEGER NOT NULL DEFAULT 0,
    route            TEXT CHECK (route IN ('in_app','os_toast','os_task','email','push',
                                           'sms_android','sms_modem','sms_aggregator')),
    provider_ref     TEXT,
    error            TEXT
) STRICT;
CREATE UNIQUE INDEX reminder_log_by_notification ON reminder_log(notification_id, attempt_no);

-- Copies placed outside the app on this PC.
CREATE TABLE staged_trigger (
    trigger_id       TEXT PRIMARY KEY,
    notification_id  TEXT NOT NULL REFERENCES notification(notification_id) ON DELETE CASCADE,
    kind             TEXT NOT NULL CHECK (kind IN ('os_toast','os_task','ntfy','ics')),
    external_ref     TEXT NOT NULL,                  -- toast tag, task name, ntfy sequence ID or iCalendar UID
    staged_at        INTEGER NOT NULL,
    withdrawn_at     INTEGER,
    UNIQUE (kind, external_ref)
) STRICT;

-- ===== What a shredded tender leaves, and the section files =====

-- One row for each Work Pack this PC has purged (FR-23, FR-88): its ID, which is the tender's,
-- and the time of the shred. A purged Work Pack takes no event, key or file again.
CREATE TABLE shredded_work_pack (
    workpack_id  TEXT PRIMARY KEY,
    shredded_at  INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- This PC's copy of each section version: the sealed bytes as they travel through the Work
-- Pack, and the draft they decrypt to. Both are tender content. They live here, under the
-- store key, so that the purge deletes them with the events and `secure_delete` zeroes them.
CREATE TABLE section_file (
    workpack_id  TEXT NOT NULL,
    version_id   TEXT NOT NULL,                       -- the hash of `sealed`
    sealed       BLOB NOT NULL,
    draft        BLOB NOT NULL,
    PRIMARY KEY (workpack_id, version_id)
) STRICT;

-- ===== Rows carried across =====

INSERT INTO sync_event SELECT seq, workpack_id, event_id, device_id, hlc, event_type, event FROM kept_event;
INSERT INTO outbox SELECT seq, workpack_id, event_id FROM kept_outbox;
INSERT INTO section_file SELECT workpack_id, version_id, sealed, draft FROM kept_section_file;
INSERT INTO shredded_work_pack SELECT workpack_id, shredded_at FROM kept_tombstone;
DROP TABLE kept_event;
DROP TABLE kept_outbox;
DROP TABLE kept_section_file;
DROP TABLE kept_tombstone;

-- ===== Triggers =====

CREATE TRIGGER t01_version_no_update BEFORE UPDATE ON section_version
BEGIN SELECT RAISE(ABORT, 'T-01: section_version is immutable'); END;

CREATE TRIGGER t01_event_no_update BEFORE UPDATE ON sync_event
BEGIN SELECT RAISE(ABORT, 'T-01: sync_event is immutable'); END;

-- An event leaves the store only with its shredded tender (C-15).
CREATE TRIGGER t01_event_no_delete BEFORE DELETE ON sync_event
WHEN NOT EXISTS (SELECT 1 FROM tender t WHERE t.tender_id = OLD.workpack_id AND t.status = 'shredded')
BEGIN SELECT RAISE(ABORT, 'T-01: sync_event is immutable'); END;

CREATE TRIGGER t03_met_needs_evidence BEFORE UPDATE OF status ON requirement
WHEN NEW.status = 'met' AND NEW.override_reason IS NULL
  AND NOT EXISTS (SELECT 1 FROM evidence_link e WHERE e.tender_id = NEW.tender_id AND e.req_id = NEW.req_id)
BEGIN SELECT RAISE(ABORT, 'T-03: met requires evidence or a logged override'); END;

CREATE TRIGGER t04_open_needs_deadline BEFORE UPDATE OF status ON tender
WHEN NEW.status = 'open'
  AND (NEW.deadline_at IS NULL OR NEW.tz_name IS NULL
       OR NEW.submission_method IS NULL OR NEW.confirmed_at IS NULL)
BEGIN SELECT RAISE(ABORT, 'T-04: open requires a confirmed deadline'); END;

CREATE TRIGGER t07_superseded_readonly BEFORE UPDATE ON requirement
WHEN OLD.superseded IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'T-07: superseded requirements are read-only'); END;

CREATE TRIGGER t08_accept_needs_source BEFORE UPDATE OF decision ON suggestion
WHEN NEW.decision = 'accepted' AND (NEW.checks_passed = 0 OR NOT EXISTS
  (SELECT 1 FROM suggestion_source s WHERE s.suggestion_id = NEW.suggestion_id))
BEGIN SELECT RAISE(ABORT, 'T-08: accept requires passed checks and a source'); END;
