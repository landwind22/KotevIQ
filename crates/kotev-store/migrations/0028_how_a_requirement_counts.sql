-- "Met" without a document in date is a true answer now. It counts half, and it closes no gate (ADR-0082). The full
-- score still needs a document, the Authority's reason, or a requirement that asks for no document: the table checks it.
DROP TRIGGER t03_met_needs_evidence;

CREATE TABLE readiness_line_new (
    tender_id           TEXT NOT NULL,
    section_id          TEXT NOT NULL,
    req_id              TEXT NOT NULL,
    weight_thousandths  INTEGER NOT NULL CHECK (weight_thousandths > 0),     -- C-05
    score               REAL NOT NULL CHECK (score IN (0, 0.25, 0.5, 1)),    -- C-05
    reason              TEXT NOT NULL CHECK (reason IN
                            ('met_with_evidence','met_by_authority_reason','met_without_need_of_evidence',
                             'met_but_evidence_expired','met_without_evidence','partly_met',
                             'partly_met_but_evidence_expired','partly_met_without_evidence','not_met','not_found',
                             'not_answered_yet')),
    is_gate             INTEGER NOT NULL CHECK (is_gate IN (0,1)),
    needs_document      INTEGER NOT NULL CHECK (needs_document IN (0,1)),
    blocks_gate         INTEGER NOT NULL CHECK (blocks_gate IN (0,1)),
    PRIMARY KEY (tender_id, section_id, req_id),
    FOREIGN KEY (tender_id, section_id) REFERENCES section(tender_id, section_id) ON DELETE CASCADE,
    FOREIGN KEY (tender_id, req_id) REFERENCES requirement(tender_id, req_id) ON DELETE CASCADE,
    CONSTRAINT t03_full_score_needs_proof CHECK (score < 1 OR reason IN
        ('met_with_evidence','met_by_authority_reason','met_without_need_of_evidence'))
) STRICT;
-- The lines hold the last score by the old formula. The next commit of each tender writes them anew.
DROP TABLE readiness_line;
ALTER TABLE readiness_line_new RENAME TO readiness_line;

-- What a saved score was made of. Points from before this have no counts and no reason for their move.
-- The work can be more than the whole scale: it makes up for a scope that shrank, and it holds what lies between the
-- saved score and the state before the commit.
ALTER TABLE tender_readiness_snapshot ADD COLUMN model INTEGER NOT NULL DEFAULT 1 CHECK (model >= 1);
ALTER TABLE tender_readiness_snapshot ADD COLUMN scope_bp INTEGER CHECK (scope_bp BETWEEN -10000 AND 10000);
ALTER TABLE tender_readiness_snapshot ADD COLUMN expired_bp INTEGER CHECK (expired_bp BETWEEN -10000 AND 10000);
ALTER TABLE tender_readiness_snapshot ADD COLUMN work_bp INTEGER CHECK (work_bp BETWEEN -20000 AND 20000);
ALTER TABLE tender_readiness_snapshot ADD COLUMN counts TEXT CHECK (json_valid(counts));
ALTER TABLE readiness_snapshot ADD COLUMN model INTEGER NOT NULL DEFAULT 1 CHECK (model >= 1);
ALTER TABLE readiness_snapshot ADD COLUMN others_bp INTEGER CHECK (others_bp BETWEEN 0 AND 10000);
ALTER TABLE readiness_snapshot ADD COLUMN counts TEXT CHECK (json_valid(counts));
