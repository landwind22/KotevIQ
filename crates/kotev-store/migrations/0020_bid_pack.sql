-- A release is one zip file since ADR-0065. SQLite cannot change a CHECK, so the table is rebuilt.
CREATE TABLE release_file_next (
    tender_id   TEXT NOT NULL,
    round       INTEGER NOT NULL CHECK (round >= 1),
    format      TEXT NOT NULL CHECK (format IN ('docx','txt','zip')),
    filename    TEXT NOT NULL,
    sha256      TEXT NOT NULL,
    content     BLOB NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (tender_id, round)
) STRICT;
INSERT INTO release_file_next SELECT tender_id, round, format, filename, sha256, content, created_at FROM release_file;
DROP TABLE release_file;
ALTER TABLE release_file_next RENAME TO release_file;
