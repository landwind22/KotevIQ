CREATE TABLE release_file (
    tender_id   TEXT NOT NULL,
    round       INTEGER NOT NULL CHECK (round >= 1),
    format      TEXT NOT NULL CHECK (format IN ('docx','txt')),
    filename    TEXT NOT NULL,
    sha256      TEXT NOT NULL,
    content     BLOB NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (tender_id, round)
) STRICT;

CREATE INDEX idx_suggestion_tender ON suggestion(tender_id);
CREATE INDEX idx_source_file_locked ON source_file(locked) WHERE locked = 1;
CREATE INDEX idx_outbox_event_id ON outbox(event_id);

ALTER TABLE heritage_folder ADD COLUMN folder_id TEXT;

CREATE TABLE notification_address (
    recipient_key  TEXT PRIMARY KEY,
    email          TEXT,
    push_endpoint  TEXT,
    sms_number     TEXT,
    time_zone      TEXT NOT NULL DEFAULT 'UTC',
    bid_manager    INTEGER NOT NULL DEFAULT 0 CHECK (bid_manager IN (0, 1)),
    updated_at     INTEGER NOT NULL
) STRICT;

CREATE TABLE local_licence (
    singleton   INTEGER PRIMARY KEY CHECK (singleton = 1),
    bytes       BLOB NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;
