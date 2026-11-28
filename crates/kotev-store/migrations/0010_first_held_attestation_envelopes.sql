-- Each event keeps this PC's clock at the moment the PC first held it. The retention
-- confirmation counts from it, and the clock alert compares it with the time the author
-- wrote, so a later copy of the event never moves it. Rows from before this version have none.
--
-- A stored event now keeps the recovery key's attestation itself, not a flag, so the PC can
-- seal its own attested event again. The one change T-01 allows is still the attested copy
-- of a name replacing the unattested one. Events stored with the old flag read as unattested.

ALTER TABLE sync_event ADD COLUMN first_held_at INTEGER;

DROP TRIGGER t01_event_no_update;

CREATE TRIGGER t01_event_no_update BEFORE UPDATE ON sync_event
WHEN NOT (
    NEW.seq IS OLD.seq AND NEW.workpack_id IS OLD.workpack_id AND NEW.event_id IS OLD.event_id
    AND NEW.device_id IS OLD.device_id AND NEW.event_type IS OLD.event_type
    AND NEW.first_held_at IS OLD.first_held_at
    AND json_extract(OLD.event, '$.attestation') IS NULL AND json_extract(NEW.event, '$.attestation') IS NOT NULL
    AND json_remove(OLD.event, '$.attestation') IS json_remove(NEW.event, '$.attestation')
)
BEGIN SELECT RAISE(ABORT, 'T-01: sync_event is immutable'); END;

-- The sealed envelope of each event this PC holds, as it travels, so the PC can put back one
-- the Work Pack lost. A purge deletes them with the events.
CREATE TABLE sync_envelope (
    workpack_id  TEXT NOT NULL,
    event_id     TEXT NOT NULL,
    envelope     BLOB NOT NULL,
    PRIMARY KEY (workpack_id, event_id)
) STRICT, WITHOUT ROWID;
