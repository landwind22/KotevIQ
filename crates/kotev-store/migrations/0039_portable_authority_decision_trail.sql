CREATE TABLE transferred_decision (
    tender_id      TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    from_device_id TEXT NOT NULL,
    suggestion_id  TEXT NOT NULL,
    step_index     INTEGER NOT NULL CHECK (step_index >= 0),
    req_id         TEXT NOT NULL,
    text           TEXT NOT NULL,
    origin         TEXT NOT NULL CHECK (origin IN ('own_record','external')),
    decision       TEXT NOT NULL CHECK (decision IN ('accepted','rejected','taken_back')),
    decided_at     INTEGER NOT NULL,
    decided_by     TEXT,
    reason         TEXT,
    lead           TEXT CHECK (lead IS NULL OR json_valid(lead)),
    PRIMARY KEY (tender_id, from_device_id, suggestion_id, step_index)
) STRICT;

CREATE INDEX idx_transferred_decision_tender
    ON transferred_decision (tender_id, decided_at, step_index, from_device_id, suggestion_id);

CREATE TABLE imported_decision_trail (
    tender_id        TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    signer_device_id TEXT NOT NULL,
    written_at       INTEGER NOT NULL CHECK (written_at >= 0),
    PRIMARY KEY (tender_id, signer_device_id, written_at)
) STRICT;

CREATE TABLE decision_trail_outbox (
    tender_id    TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    recipient_id TEXT NOT NULL,
    written_at   INTEGER NOT NULL CHECK (written_at >= 0),
    payload      BLOB NOT NULL,
    PRIMARY KEY (tender_id, recipient_id, written_at)
) STRICT;

CREATE TABLE sent_decision_trail (
    tender_id       TEXT NOT NULL PRIMARY KEY REFERENCES tender(tender_id) ON DELETE CASCADE,
    last_written_at INTEGER NOT NULL CHECK (last_written_at >= 0)
) STRICT;
