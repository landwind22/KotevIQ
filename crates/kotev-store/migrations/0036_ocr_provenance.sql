-- Local OCR provenance on heritage chunks, tender pages, and OCR run ledger (ADR-0103).
-- Local only: none of these columns or tables sync.

ALTER TABLE chunk ADD COLUMN ocr_used INTEGER NOT NULL DEFAULT 0 CHECK (ocr_used IN (0, 1));
ALTER TABLE chunk ADD COLUMN ocr_confidence INTEGER CHECK (ocr_confidence IS NULL OR (ocr_confidence BETWEEN 0 AND 100));

ALTER TABLE tender_page ADD COLUMN ocr_used INTEGER NOT NULL DEFAULT 0 CHECK (ocr_used IN (0, 1));
ALTER TABLE tender_page ADD COLUMN ocr_confidence INTEGER CHECK (ocr_confidence IS NULL OR (ocr_confidence BETWEEN 0 AND 100));
ALTER TABLE tender_page ADD COLUMN page_kind TEXT NOT NULL DEFAULT 'native' CHECK (page_kind IN ('native', 'scan', 'garbled_text', 'image'));
ALTER TABLE tender_page ADD COLUMN blocks_json TEXT;

CREATE TABLE ocr_run (
    run_id                TEXT PRIMARY KEY,
    tender_id             TEXT,
    doc_id                TEXT,
    source_file_id        TEXT REFERENCES source_file(file_id) ON DELETE CASCADE,
    doc_sha256            TEXT NOT NULL,
    engine                TEXT NOT NULL,
    model_manifest_sha256 TEXT,
    languages_json        TEXT NOT NULL,
    pages_total           INTEGER NOT NULL CHECK (pages_total >= 0),
    pages_ocr             INTEGER NOT NULL CHECK (pages_ocr >= 0),
    mean_confidence       INTEGER CHECK (mean_confidence IS NULL OR (mean_confidence BETWEEN 0 AND 100)),
    min_confidence        INTEGER CHECK (min_confidence IS NULL OR (min_confidence BETWEEN 0 AND 100)),
    created_at            INTEGER NOT NULL
) STRICT;

CREATE INDEX ocr_run_by_tender ON ocr_run(tender_id) WHERE tender_id IS NOT NULL;
CREATE INDEX ocr_run_by_doc ON ocr_run(doc_id) WHERE doc_id IS NOT NULL;
CREATE INDEX ocr_run_by_source_file ON ocr_run(source_file_id) WHERE source_file_id IS NOT NULL;
