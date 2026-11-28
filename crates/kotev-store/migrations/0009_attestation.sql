-- One name is one content, and two copies of a name differ only in whether `open` read the
-- recovery key's attestation. A store that holds a name without it takes the attested copy,
-- so the fold never depends on which copy came first. Nothing else about a stored event
-- ever changes.

DROP TRIGGER t01_event_no_update;

CREATE TRIGGER t01_event_no_update BEFORE UPDATE ON sync_event
WHEN NOT (
    NEW.seq IS OLD.seq AND NEW.workpack_id IS OLD.workpack_id AND NEW.event_id IS OLD.event_id
    AND NEW.device_id IS OLD.device_id AND NEW.event_type IS OLD.event_type
    AND json_extract(OLD.event, '$.attested') IS 0 AND json_extract(NEW.event, '$.attested') IS 1
    AND json_remove(OLD.event, '$.attested') IS json_remove(NEW.event, '$.attested')
)
BEGIN SELECT RAISE(ABORT, 'T-01: sync_event is immutable'); END;
