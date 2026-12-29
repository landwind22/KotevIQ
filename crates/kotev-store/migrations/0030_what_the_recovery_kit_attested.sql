-- A change of the recovery kit lists what the earlier kits attested, for the PCs that join later (ADR-0091). The rows
-- outlive their tenders, because an early deletion is such an event. A name is a salted hash, so it tells nothing.
CREATE TABLE attested_event (
    seq      INTEGER PRIMARY KEY, -- the order in which this PC heard of them
    event_id TEXT NOT NULL UNIQUE,
    opened   INTEGER NOT NULL     -- 0 when this PC had no key to open it
) STRICT;
INSERT INTO attested_event (event_id, opened)
    SELECT event_id, 1 FROM sync_event
    WHERE event_type IN ('TakeOver', 'TenderShredRequested') AND json_extract(event, '$.payload.office') = 'authority'
        AND json_extract(event, '$.attestation') IS NOT NULL
    ORDER BY seq;
