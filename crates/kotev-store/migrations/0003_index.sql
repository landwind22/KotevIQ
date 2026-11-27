-- The hybrid index over this PC's own files. Local only: paths and chunk text never sync.

CREATE TABLE source_file (
    file_id         TEXT PRIMARY KEY,
    folder_id       TEXT NOT NULL,
    path            TEXT NOT NULL UNIQUE,
    sha256          TEXT NOT NULL,
    size            INTEGER NOT NULL CHECK (size >= 0),
    modified_at     INTEGER NOT NULL,
    doc_date        TEXT,
    doc_type        TEXT,
    client_guess    TEXT,
    project_guess   TEXT,
    ours            INTEGER CHECK (ours IN (0,1)),       -- FR-106 ownership rule
    locked          INTEGER NOT NULL DEFAULT 0 CHECK (locked IN (0,1)),
    privacy_flags   TEXT,
    validity_flags  TEXT,
    indexed_at      INTEGER
) STRICT;

CREATE TABLE chunk (
    chunk_rowid   INTEGER PRIMARY KEY,
    file_id       TEXT NOT NULL REFERENCES source_file(file_id) ON DELETE CASCADE,
    page          INTEGER CHECK (page >= 1),
    heading_path  TEXT,                                  -- JSON array, outermost heading first
    text          TEXT NOT NULL
) STRICT;
CREATE INDEX chunk_by_file ON chunk(file_id);

CREATE VIRTUAL TABLE chunk_fts USING fts5(text, heading_path, content='chunk', content_rowid='chunk_rowid');
CREATE VIRTUAL TABLE chunk_vec USING vec0(embedding float[256]);       -- MRL-truncated

CREATE TABLE match (
    match_id     TEXT PRIMARY KEY,
    req_id       TEXT NOT NULL,                          -- logical link to requirement
    chunk_rowid  INTEGER REFERENCES chunk(chunk_rowid) ON DELETE CASCADE,
    fused_score  REAL NOT NULL,
    user_rating  TEXT CHECK (user_rating IN ('useful_known','useful_forgotten','not_useful')),
    rated_at     INTEGER
) STRICT;

-- ===== T-05: keep the keyword and vector tables in step with chunk =====

CREATE TRIGGER t05_chunk_ai AFTER INSERT ON chunk BEGIN
    INSERT INTO chunk_fts(rowid, text, heading_path) VALUES (NEW.chunk_rowid, NEW.text, NEW.heading_path);
END;

CREATE TRIGGER t05_chunk_au AFTER UPDATE ON chunk BEGIN
    INSERT INTO chunk_fts(chunk_fts, rowid, text, heading_path)
        VALUES ('delete', OLD.chunk_rowid, OLD.text, OLD.heading_path);
    INSERT INTO chunk_fts(rowid, text, heading_path) VALUES (NEW.chunk_rowid, NEW.text, NEW.heading_path);
END;

CREATE TRIGGER t05_chunk_ad AFTER DELETE ON chunk BEGIN
    INSERT INTO chunk_fts(chunk_fts, rowid, text, heading_path)
        VALUES ('delete', OLD.chunk_rowid, OLD.text, OLD.heading_path);
    DELETE FROM chunk_vec WHERE rowid = OLD.chunk_rowid;
END;
