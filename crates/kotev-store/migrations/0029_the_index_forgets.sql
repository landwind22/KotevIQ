-- A delete reads the counts that the word index keeps of itself. If they are damaged, it fails, and the app would not
-- open for an index that can be written anew. So this comes first.
INSERT INTO chunk_fts(chunk_fts) VALUES ('rebuild');

-- A file that was replaced by a password-protected one kept the text it had before. Foreign keys are off here, so
-- the matches do not follow by themselves.
DELETE FROM match WHERE chunk_rowid IN
    (SELECT c.chunk_rowid FROM chunk c JOIN source_file f ON f.file_id = c.file_id WHERE f.locked = 1);
DELETE FROM chunk WHERE file_id IN (SELECT file_id FROM source_file WHERE locked = 1);
UPDATE source_file SET margins = '' WHERE locked = 1;

-- FTS5 only marks a deleted word, and the word itself stays until a merge, `secure_delete` or not. This writes the
-- word index anew, without the words of the files that left it before `tidy_word_index` existed.
INSERT INTO chunk_fts(chunk_fts) VALUES ('rebuild');
