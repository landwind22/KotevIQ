-- T-06: a status change queues a readiness recompute. The fold consumes the row
-- after it writes the new snapshots, so the queue never holds finished work.

CREATE TABLE readiness_recompute (
    tender_id  TEXT PRIMARY KEY REFERENCES tender(tender_id) ON DELETE CASCADE,
    reason     TEXT NOT NULL CHECK (reason IN ('requirement', 'missing_item')),
    queued_at  INTEGER NOT NULL
) STRICT;

CREATE TRIGGER t06_requirement_status AFTER UPDATE OF status ON requirement
BEGIN
    INSERT INTO readiness_recompute (tender_id, reason, queued_at)
    VALUES (NEW.tender_id, 'requirement', 0)
    ON CONFLICT(tender_id) DO UPDATE SET reason = excluded.reason, queued_at = excluded.queued_at;
END;

CREATE TRIGGER t06_missing_item_status AFTER UPDATE OF status ON missing_item
BEGIN
    INSERT INTO readiness_recompute (tender_id, reason, queued_at)
    VALUES (NEW.tender_id, 'missing_item', 0)
    ON CONFLICT(tender_id) DO UPDATE SET reason = excluded.reason, queued_at = excluded.queued_at;
END;
