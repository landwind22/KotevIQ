-- The blind test of a released bid (FR-100, ADR-0094). The table before held one score for each tender, that of one
-- person, and no score of the bid before Final Polish. No release wrote to it.
DROP TABLE evaluator_scorecard;

-- What one evaluator got. It goes with the tender.
CREATE TABLE blind_pack (
    tender_id       TEXT NOT NULL REFERENCES tender(tender_id) ON DELETE CASCADE,
    round           INTEGER NOT NULL CHECK (round >= 1),
    evaluator       INTEGER NOT NULL CHECK (evaluator IN (1,2)),
    code            TEXT NOT NULL UNIQUE,                                 -- stands on the score sheet
    polished_first  INTEGER NOT NULL CHECK (polished_first IN (0,1)),     -- the two evaluators read in opposite order
    agreed_gap_bp   INTEGER NOT NULL CHECK (agreed_gap_bp BETWEEN 1 AND 10000),
    rail_bp         INTEGER NOT NULL CHECK (rail_bp BETWEEN 0 AND 10000),
    criteria        TEXT NOT NULL CHECK (json_valid(criteria)),           -- requirement IDs and weights, no words
    made_at         INTEGER NOT NULL,
    PRIMARY KEY (tender_id, round, evaluator)
) STRICT;

-- What came of it. It outlives the tender, as the Success Log does, and holds numbers beside the title.
CREATE TABLE blind_score (
    tender_id        TEXT NOT NULL,
    round            INTEGER NOT NULL CHECK (round >= 1),
    evaluator        INTEGER NOT NULL CHECK (evaluator IN (1,2)),
    title            TEXT NOT NULL,
    original_bp      INTEGER NOT NULL CHECK (original_bp BETWEEN 0 AND 10000),
    polished_bp      INTEGER NOT NULL CHECK (polished_bp BETWEEN 0 AND 10000),
    rail_bp          INTEGER NOT NULL CHECK (rail_bp BETWEEN 0 AND 10000),
    agreed_gap_bp    INTEGER NOT NULL CHECK (agreed_gap_bp BETWEEN 1 AND 10000),
    no_answer_found  INTEGER NOT NULL CHECK (no_answer_found >= 0),
    scored_at        INTEGER NOT NULL,
    PRIMARY KEY (tender_id, round, evaluator)
) STRICT;
