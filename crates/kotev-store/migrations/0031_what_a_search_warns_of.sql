-- The names of other clients stand in the same signed file as the organisation's own names (ADR-0092).
ALTER TABLE organisation_names ADD COLUMN clients TEXT NOT NULL DEFAULT '[]';                 -- JSON array

-- `source_file.privacy_flags` now keeps what the rules found in the text of a file. It is NULL until a search meets the
-- file, and again once the file was read anew. A later change of the rules has to set it to NULL.
UPDATE source_file SET privacy_flags = NULL;
-- Another number each time that the file is read, because a better reader finds other text in the same bytes.
ALTER TABLE source_file ADD COLUMN text_no INTEGER NOT NULL DEFAULT 0;
-- Whether the passage was cut inside a paragraph that the next one goes on with. Nobody noted that of an older passage. It
-- says yes, so that no notice goes unseen, until the next run reads its file again. No file has the time -1.
ALTER TABLE chunk ADD COLUMN goes_on INTEGER NOT NULL DEFAULT 1 CHECK (goes_on IN (0,1));
UPDATE source_file SET modified_at = -1;

-- The offers whose file the Bid Manager's PC holds back. The Authority gets their IDs and no words of them.
ALTER TABLE offered_passages ADD COLUMN held TEXT NOT NULL DEFAULT '[]';                      -- JSON array
-- The file in the shared folder has another form now, so each list goes out again.
UPDATE offered_passages SET sent_to = NULL;

-- What was in the file when the suggestion was drafted from it, so a file that was moved is still known as its source.
ALTER TABLE suggestion_source ADD COLUMN content TEXT;
UPDATE suggestion_source SET content = (SELECT sha256 FROM source_file WHERE file_id = source_ref);

-- The files that a person on this PC allowed to be used again although a rule flagged them. They are named by content,
-- so a copy in another folder needs no second answer, and a changed file does.
CREATE TABLE reuse_allowed (
    sha256      TEXT PRIMARY KEY CHECK (length(sha256) = 64),
    flags       TEXT NOT NULL,                                -- JSON array: what the person was told
    allowed_by  TEXT NOT NULL,
    allowed_at  INTEGER NOT NULL
) STRICT;
