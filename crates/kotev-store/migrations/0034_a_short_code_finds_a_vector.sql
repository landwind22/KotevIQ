-- A search by meaning read every vector, which is 4 KiB a passage. SQLite empties the page cache of a reader after each
-- write, so a large archive was read and decrypted again for nearly every search (ADR-0095). `chunk_code` holds one bit
-- for each of the 1,024 dimensions. A search reads those, and then the whole vectors of the closest passages only.

CREATE TABLE chunk_vector (
    chunk_rowid  INTEGER PRIMARY KEY REFERENCES chunk(chunk_rowid) ON DELETE CASCADE,
    embedding    BLOB NOT NULL CHECK (length(embedding) = 4096)   -- 1,024 little-endian float32
) STRICT;

CREATE TABLE chunk_code (
    chunk_rowid  INTEGER PRIMARY KEY REFERENCES chunk_vector(chunk_rowid) ON DELETE CASCADE,
    code         BLOB NOT NULL CHECK (length(code) = 128)         -- the signs of the vector
) STRICT;

INSERT INTO chunk_vector (chunk_rowid, embedding)
    SELECT chunk_vec.rowid, embedding FROM chunk_vec CROSS JOIN chunk ON chunk_rowid = chunk_vec.rowid;
INSERT INTO chunk_code (chunk_rowid, code)
    SELECT chunk_rowid, vec_quantize_binary(vec_f32(embedding)) FROM chunk_vector;

DROP TRIGGER t05_chunk_ad;
CREATE TRIGGER t05_chunk_ad AFTER DELETE ON chunk BEGIN
    INSERT INTO chunk_fts(chunk_fts, rowid, text, heading_path)
        VALUES ('delete', OLD.chunk_rowid, OLD.text, OLD.heading_path);
END;

DROP TABLE chunk_vec;
