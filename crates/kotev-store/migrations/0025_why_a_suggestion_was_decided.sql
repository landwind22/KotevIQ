-- A decision outlives the row of its requirement. A requirement that an addendum replaced is read-only (T-07), so a late
-- event that changes it deletes the row and writes it again, and that took the suggestion along.
CREATE TABLE suggestion_kept (
    suggestion_id  TEXT PRIMARY KEY,
    tender_id      TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    req_id         TEXT NOT NULL,
    round          INTEGER NOT NULL,
    text           TEXT NOT NULL,
    anchor         TEXT NOT NULL,
    origin         TEXT NOT NULL CHECK (origin IN ('own_record','external')),
    checks         TEXT NOT NULL,          -- JSON: freshness, confidentiality, consistency, coverage
    checks_passed  INTEGER NOT NULL CHECK (checks_passed IN (0,1)),
    decision       TEXT NOT NULL DEFAULT 'proposed' CHECK (decision IN ('proposed','accepted','rejected')),
    decided_at     INTEGER,
    proposed_at    INTEGER
) STRICT;

INSERT INTO suggestion_kept
SELECT suggestion_id, tender_id, req_id, round, text, anchor, origin, checks, checks_passed, decision, decided_at,
       proposed_at
FROM suggestion;

DROP TABLE suggestion;
ALTER TABLE suggestion_kept RENAME TO suggestion;
CREATE INDEX idx_suggestion_tender ON suggestion(tender_id);
CREATE INDEX idx_suggestion_decision_decided ON suggestion(tender_id, decision, decided_at);
CREATE TRIGGER t08_accept_needs_source BEFORE UPDATE OF decision ON suggestion
WHEN NEW.decision = 'accepted' AND (NEW.checks_passed = 0 OR NOT EXISTS
  (SELECT 1 FROM suggestion_source s WHERE s.suggestion_id = NEW.suggestion_id))
BEGIN SELECT RAISE(ABORT, 'T-08: accept requires passed checks and a source'); END;

-- Each decision on a suggestion, as it was made: who, when, why, and what the lead had given at that moment: the
-- section, its latest draft and the claim for the requirement (ADR-0075). A decision that is taken back stays here.
-- Decisions from before this name nobody and no reason.
CREATE TABLE suggestion_decision (
    decision_no    INTEGER PRIMARY KEY,
    suggestion_id  TEXT NOT NULL REFERENCES suggestion(suggestion_id) ON DELETE CASCADE,
    decision       TEXT NOT NULL CHECK (decision IN ('accepted','rejected','taken_back')),
    decided_at     INTEGER NOT NULL,
    decided_by     TEXT,
    reason         TEXT,
    lead           TEXT CHECK (lead IS NULL OR json_valid(lead))
) STRICT;

CREATE INDEX suggestion_decision_by_suggestion ON suggestion_decision (suggestion_id, decision_no);

INSERT INTO suggestion_decision (suggestion_id, decision, decided_at)
SELECT suggestion_id, decision, decided_at FROM suggestion
WHERE decision <> 'proposed' AND decided_at IS NOT NULL ORDER BY decided_at, suggestion_id;
