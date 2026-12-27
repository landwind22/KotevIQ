-- The names the organisation goes by, as one signed file of the Authority's PC states them. Whose document a
-- file is follows from its text and these names at the moment of the search, so nothing keeps it (ADR-0071).
CREATE TABLE organisation_names (
    id                INTEGER PRIMARY KEY CHECK (id = 1),
    signer_device_id  TEXT NOT NULL,
    serial            INTEGER NOT NULL CHECK (serial >= 1),
    names             TEXT NOT NULL,                         -- JSON array
    -- 1 from when the Authority enters them on this PC until the shared folder holds them.
    is_waiting        INTEGER NOT NULL DEFAULT 0 CHECK (is_waiting IN (0, 1))
) STRICT;

-- Nothing ever wrote this.
ALTER TABLE source_file DROP COLUMN ours;

-- The words of the page headers and footers. A letterhead is often the only place that names the organisation.
-- No search finds them.
ALTER TABLE source_file ADD COLUMN margins TEXT NOT NULL DEFAULT '';
-- No file has this time, so the next run reads each one again and fills the column.
UPDATE source_file SET modified_at = -1;
