-- When this PC first saw each device listed in a directory it enrolled with or adopted, by its own
-- clock at that moment. A thief cannot set this clock, so a team PC that took the directory before a
-- loss tells a PC listed before the loss from one first seen after it (ADR-0048). A row is written
-- once and never changed. It belongs to the organisation, not to a tender, so no purge deletes it.
CREATE TABLE device_listed (
    device_id        TEXT PRIMARY KEY,
    first_listed_at  INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
