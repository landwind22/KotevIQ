-- The name and the text of each source, so the Authority can compare a suggestion with what it was checked
-- against, even after the file changed or left the index (ADR-0070).
ALTER TABLE suggestion_source ADD COLUMN title TEXT;
ALTER TABLE suggestion_source ADD COLUMN passage TEXT;
