-- Local archive tables. None of these rows sync.

CREATE TABLE tender_page (
    tender_id  TEXT NOT NULL,
    doc_id     TEXT NOT NULL,
    page       INTEGER NOT NULL CHECK (page >= 1),
    text       TEXT NOT NULL,
    PRIMARY KEY (tender_id, doc_id, page)
) STRICT;

CREATE TABLE reference_library_source (
    name            TEXT PRIMARY KEY,
    licence         TEXT NOT NULL,
    redistribution  TEXT NOT NULL,
    sha256          TEXT NOT NULL,
    text            TEXT NOT NULL,
    version         INTEGER NOT NULL
) STRICT;

CREATE TABLE proven_set_item (
    key_id     TEXT NOT NULL,
    file_name  TEXT NOT NULL,
    note       TEXT NOT NULL,
    PRIMARY KEY (key_id, file_name)
) STRICT;

CREATE TABLE proven_set_handover (
    handover_id  TEXT PRIMARY KEY,
    from_key_id  TEXT NOT NULL,
    payload      TEXT NOT NULL,
    handed_at    INTEGER NOT NULL
) STRICT;
