-- Reminder rows as `kotev_deadline::schedule::tick` plans them (ADR-0028). No version before
-- this one wrote `notification`, so it is rebuilt empty rather than altered.
--
-- A row names the deadline it was planned for and its generation, as the dedupe key does. A
-- status with a way out carries its instant: `claimed_at` while sending, `retry_at` once failed.
-- The message is built from the tender at the moment it is sent, so no row keeps a payload (C-12).
DROP TABLE notification;
CREATE TABLE notification (
    notification_id  TEXT PRIMARY KEY,
    tender_id        TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    milestone_id     TEXT REFERENCES milestone(milestone_id) ON DELETE CASCADE,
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
    dedupe_key       TEXT NOT NULL UNIQUE
) STRICT;
CREATE INDEX notification_by_tender ON notification(tender_id);

-- One row per attempt, numbered from 1 for each reminder. `sent_at` is when the attempt was
-- made, whether it went out or failed.
CREATE UNIQUE INDEX reminder_log_by_notification ON reminder_log(notification_id, attempt_no);
