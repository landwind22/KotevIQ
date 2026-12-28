-- The passages that a Bid Manager offers to the Authority for a tender (FR-110, ADR-0078). One row holds the whole list
-- of one PC as that PC last wrote it. The PC of the Bid Manager keeps its own row, and the PC of the Authority the rows
-- that it took in. Deleting the tender deletes them (C-15).
CREATE TABLE offered_passages (
    tender_id    TEXT NOT NULL,
    device_id    TEXT NOT NULL,
    offered_by   TEXT NOT NULL,
    written_at   INTEGER NOT NULL,
    offers       TEXT NOT NULL CHECK (json_valid(offers)),
    -- The PC of the Authority that this list was last written for into the shared folder. Empty until it is there.
    sent_to      TEXT,
    PRIMARY KEY (tender_id, device_id)
) STRICT;

-- An offered passage names its file by the content.
CREATE INDEX source_file_content ON source_file (sha256);

-- Who offered the passage behind a text. Empty for a file of the Authority's own PC.
ALTER TABLE suggestion_source ADD COLUMN offered_by TEXT;
