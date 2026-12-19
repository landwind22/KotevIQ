-- BAAI/bge-m3 outputs native 1,024-dimensional dense embeddings (not MRL-truncated to 256,
-- ADR-0057). Recreate chunk_vec at float[1024] with cosine distance; no embedding model was
-- pinned before this migration.
DROP TABLE chunk_vec;
CREATE VIRTUAL TABLE chunk_vec USING vec0(embedding float[1024] distance_metric=cosine);
