-- Local-only tables. Nothing here is synced.

-- Final Polish suggestions. Authority PC only, until Approve.
CREATE TABLE suggestion (
    suggestion_id  TEXT PRIMARY KEY,
    req_id         TEXT NOT NULL REFERENCES requirement(req_id) ON DELETE CASCADE,
    round          INTEGER NOT NULL,
    text           TEXT NOT NULL,
    anchor         TEXT NOT NULL,
    origin         TEXT NOT NULL CHECK (origin IN ('own_record','external')),
    checks         TEXT NOT NULL,          -- JSON: freshness, confidentiality, consistency, coverage
    checks_passed  INTEGER NOT NULL CHECK (checks_passed IN (0,1)),
    decision       TEXT NOT NULL DEFAULT 'proposed' CHECK (decision IN ('proposed','accepted','rejected')),
    decided_at     INTEGER
) STRICT;

CREATE TABLE suggestion_source (
    suggestion_id  TEXT NOT NULL REFERENCES suggestion(suggestion_id) ON DELETE CASCADE,
    source_ref     TEXT NOT NULL,          -- local file_id or reference item
    page           INTEGER,
    doc_date       TEXT,
    stale          INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (suggestion_id, source_ref, page)
) STRICT;

-- The hash-chained audit log (C-14).
CREATE TABLE audit_event (
    seq           INTEGER PRIMARY KEY CHECK (seq >= 1),
    ts            INTEGER NOT NULL,
    actor_key_id  TEXT NOT NULL,
    event_type    TEXT NOT NULL,
    object_id     TEXT,
    payload_hash  TEXT NOT NULL,
    prev_hash     TEXT,
    hash          TEXT NOT NULL
) STRICT;

CREATE TABLE notification (
    notification_id  TEXT PRIMARY KEY,
    tender_id        TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    milestone_id     TEXT REFERENCES milestone(milestone_id) ON DELETE CASCADE,
    code             TEXT NOT NULL,                  -- N-01 ... N-20
    channel          TEXT NOT NULL CHECK (channel IN ('in_app','os','ics','email','push','sms')),
    recipient_key    TEXT NOT NULL,
    payload          TEXT NOT NULL,                  -- allow-listed fields only (C-12)
    scheduled_at     INTEGER NOT NULL,
    status           TEXT NOT NULL DEFAULT 'scheduled' CHECK (status IN
                         ('scheduled','sent','delivered','failed','escalated','sending','cancelled')),
    dedupe_key       TEXT NOT NULL UNIQUE
) STRICT;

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

CREATE TABLE external_send_log (
    send_id       TEXT PRIMARY KEY,
    tender_id     TEXT NOT NULL,                     -- kept after the tender is shredded
    provider      TEXT NOT NULL,
    excerpt_hash  TEXT NOT NULL,                     -- never the text (C-13)
    redactions    INTEGER NOT NULL,
    confirmed_by  TEXT NOT NULL,
    sent_at       INTEGER NOT NULL
) STRICT;

-- Organisation policy as this PC last received it, one row.
CREATE TABLE org_policy (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    policy  TEXT NOT NULL CHECK (json_valid(policy))
) STRICT;

-- FR-86: a section is private until its owner marks it publishable.
CREATE TABLE section_publish (
    section_id   TEXT PRIMARY KEY,
    publishable  INTEGER NOT NULL CHECK (publishable IN (0,1))
) STRICT;

-- Long, resumable work: indexing, parsing, generation.
CREATE TABLE job (
    job_id          INTEGER PRIMARY KEY,
    kind            TEXT NOT NULL,
    payload         TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued','running','done','failed')),
    attempts        INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    progress_done   INTEGER NOT NULL DEFAULT 0 CHECK (progress_done >= 0),
    progress_total  INTEGER NOT NULL DEFAULT 0 CHECK (progress_total >= 0),
    error           TEXT
) STRICT;
CREATE INDEX job_by_kind ON job(kind, status, job_id);

-- ===== Triggers =====

CREATE TRIGGER t02_audit_chain BEFORE INSERT ON audit_event
WHEN NEW.seq <> COALESCE((SELECT MAX(seq) FROM audit_event), 0) + 1
  OR NEW.prev_hash IS NOT (SELECT hash FROM audit_event ORDER BY seq DESC LIMIT 1)
BEGIN SELECT RAISE(ABORT, 'T-02: audit chain broken'); END;

-- C-07: audit events are immutable.
CREATE TRIGGER c07_audit_no_update BEFORE UPDATE ON audit_event
BEGIN SELECT RAISE(ABORT, 'C-07: audit_event is append-only'); END;
CREATE TRIGGER c07_audit_no_delete BEFORE DELETE ON audit_event
BEGIN SELECT RAISE(ABORT, 'C-07: audit_event is append-only'); END;

CREATE TRIGGER t08_accept_needs_source BEFORE UPDATE OF decision ON suggestion
WHEN NEW.decision = 'accepted' AND (NEW.checks_passed = 0 OR NOT EXISTS
  (SELECT 1 FROM suggestion_source s WHERE s.suggestion_id = NEW.suggestion_id))
BEGIN SELECT RAISE(ABORT, 'T-08: accept requires passed checks and a source'); END;
