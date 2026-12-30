-- The Reference Library (FR-94, ADR-0093). The table before kept neither the place nor the date of a source, and nothing
-- searched its text. No release wrote to it, so a PC that has a library installs it again.
DROP TABLE reference_library_source;

CREATE TABLE library_source (
    name            TEXT PRIMARY KEY,
    licence         TEXT NOT NULL,
    redistribution  TEXT NOT NULL,
    jurisdiction    TEXT,                                     -- NULL for an international standard
    effective_date  TEXT,
    text            TEXT NOT NULL,                            -- with its lines, which the layout check reads (FR-93)
    version         INTEGER NOT NULL CHECK (version >= 1)     -- of the whole library, so the same in each row
) STRICT;

-- The text of the sources in passages, apart from the index of the organisation's own documents.
CREATE VIRTUAL TABLE library_passage USING fts5(source, text);
