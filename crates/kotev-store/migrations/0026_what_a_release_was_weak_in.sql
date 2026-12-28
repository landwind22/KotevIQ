-- What the last release of each tender was weak in, by department (FR-108, ADR-0077). The row holds counts and no words
-- of the tender. It has no foreign key, because it outlives the tender as the line in success_log does (C-15).
CREATE TABLE submission_quality (
    tender_id    TEXT PRIMARY KEY,
    round        INTEGER NOT NULL CHECK (round >= 1),
    released_at  INTEGER NOT NULL,
    departments  TEXT NOT NULL CHECK (json_valid(departments))
) STRICT;

-- The archive takes the score and the gates from the day of the release, and no longer from the day of the outcome.
ALTER TABLE tender_analytics_stamp DROP COLUMN submitted_score_bps;
ALTER TABLE tender_analytics_stamp DROP COLUMN submitted_gate_blocks;
ALTER TABLE tender_analytics_stamp DROP COLUMN submitted_dept_scores_json;
