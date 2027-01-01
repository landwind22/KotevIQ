-- Local-only extraction review metadata and tender source path mapping (ADR-0104).
-- None of these tables sync. No foreign key to `requirement` so event replay cannot wipe them.

CREATE TABLE requirement_review (
    tender_id            TEXT NOT NULL,
    doc_id               TEXT NOT NULL,
    req_id               TEXT NOT NULL,
    reasons_json         TEXT NOT NULL CHECK (json_valid(reasons_json)),
    critical_fields_json TEXT NOT NULL CHECK (json_valid(critical_fields_json)),
    PRIMARY KEY (tender_id, req_id)
) STRICT;

CREATE INDEX requirement_review_by_doc ON requirement_review(tender_id, doc_id);

CREATE TABLE tender_source_path (
    tender_id  TEXT NOT NULL,
    doc_id     TEXT NOT NULL,
    local_path TEXT NOT NULL,
    doc_sha256 TEXT NOT NULL,
    PRIMARY KEY (tender_id, doc_id)
) STRICT;
