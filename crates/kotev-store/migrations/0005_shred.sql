-- What a shredded tender leaves behind, and where this PC keeps its section files (ADR-0024).

-- One row for each Work Pack this PC has purged (FR-23, FR-88): two identifiers and the time
-- of the shred, and nothing of the tender's content. A purged Work Pack takes no event, key
-- or file again.
CREATE TABLE shredded_work_pack (
    workpack_id  TEXT PRIMARY KEY,
    tender_id    TEXT NOT NULL,
    shredded_at  INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- This PC's copy of each section version: the sealed bytes as they travel through the Work
-- Pack, and the draft they decrypt to. Both are tender content. They live here, under the
-- store key, so that the purge deletes them with the events and `secure_delete` zeroes them.
CREATE TABLE section_file (
    version_id   TEXT PRIMARY KEY,
    workpack_id  TEXT NOT NULL,
    sealed       BLOB NOT NULL,
    draft        BLOB NOT NULL
) STRICT;
CREATE INDEX section_file_by_workpack ON section_file(workpack_id);
