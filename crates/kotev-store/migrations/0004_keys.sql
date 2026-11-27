-- Key material and trust state of this PC. Nothing here is synced or rebuilt from events.

-- The content key of each tender and key epoch this PC holds. Deleting the rows of a Work
-- Pack destroys the tender (crypto-shredding, FR-23 and FR-88). The table has no rowid, so a
-- key lives in exactly one b-tree, and `secure_delete` zeroes it there when the row goes.
CREATE TABLE content_key (
    workpack_id  TEXT NOT NULL,
    epoch        INTEGER NOT NULL CHECK (epoch >= 0),
    key          BLOB NOT NULL CHECK (length(key) = 32),
    PRIMARY KEY (workpack_id, epoch)
) STRICT, WITHOUT ROWID;

-- The one Authority key this PC trusts, and the newest device directory it accepted under
-- that key (ADR-0015, ADR-0016). At most one row.
CREATE TABLE pinned_directory (
    id             INTEGER PRIMARY KEY CHECK (id = 1),
    authority_key  BLOB NOT NULL CHECK (length(authority_key) = 32),
    org_id         TEXT NOT NULL,
    serial         INTEGER NOT NULL CHECK (serial >= 0),
    directory      BLOB NOT NULL
) STRICT;

-- Under one Authority key the directory serial never goes back, whoever writes the row.
CREATE TRIGGER adr16_directory_serial_only_grows BEFORE UPDATE ON pinned_directory
WHEN NEW.authority_key = OLD.authority_key AND NEW.serial < OLD.serial
BEGIN
    SELECT RAISE(ABORT, 'the directory serial cannot go back');
END;
