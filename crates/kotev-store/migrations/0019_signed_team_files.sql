-- The newest status switch (FR-87) this PC accepted, with the counter that its signature covers. An
-- older signed switch put back in the shared folder has a lower one.
CREATE TABLE status_switch (
    id                INTEGER PRIMARY KEY CHECK (id = 1),
    signer_device_id  TEXT NOT NULL,
    serial            INTEGER NOT NULL CHECK (serial >= 1),
    visible           INTEGER NOT NULL
) STRICT;

-- The writer of a hand-over chooses its ID, so an ID is unique only for one holder. With the ID alone
-- as the key, one holder could take another's ID first and keep their hand-over out.
CREATE TABLE proven_set_handover_by_holder (
    from_key_id  TEXT NOT NULL,
    handover_id  TEXT NOT NULL,
    payload      TEXT NOT NULL,
    handed_at    INTEGER NOT NULL,
    PRIMARY KEY (from_key_id, handover_id)
) STRICT;
INSERT INTO proven_set_handover_by_holder (from_key_id, handover_id, payload, handed_at)
    SELECT from_key_id, handover_id, payload, handed_at FROM proven_set_handover;
DROP TABLE proven_set_handover;
ALTER TABLE proven_set_handover_by_holder RENAME TO proven_set_handover;
