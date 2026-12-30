---
status: accepted
date: 2026-12-19
decision-makers: repository owner, delegated to the engineering lead
---

# Adopt BAAI/bge-m3 (MIT) at native 1,024 dimensions for local semantic search

## Context and Problem Statement

[ADR-0019](ADR-0019-keyword-search-until-a-permissive-embedding-model-is-pinned.md) kept Heritage
Search on FTS5 keyword search alone because `EmbeddingGemma-300m` carries the non-permissive
Gemma Terms of Use ([ADR-0011](ADR-0011-model-and-data-licences.md)) and `embeddinggemma-2` was
untested in `llama.cpp`. Keyword-only search misses paraphrased clauses and cross-lingual matches
across KotevIQ's pilot languages (English, French, Arabic and Portuguese).

In addition, `crates/kotev-store/migrations/0003_index.sql` defined `chunk_vec` as
`vec0(embedding float[256])` (`EMBEDDING_DIM = 256`), assuming Matryoshka Representation Learning
(MRL) truncation. `BAAI/bge-m3` is not natively trained with MRL: truncating its 1,024-dimensional
dense vectors to 256 dimensions degrades retrieval quality. Which embedding model should KotevIQ
pin, and what store and sidecar adjustments are required to run it cleanly on CPU?

## Considered Options

- Keep keyword-only search until a three-laptop benchmark compares `embeddinggemma-2` and `bge-m3`.
- Ship `EmbeddingGemma-300m` under the Gemma Terms of Use pending counsel review.
- Adopt `BAAI/bge-m3` (MIT) via the official `ggml-org/bge-m3-Q8_0-GGUF` conversion (`bge-m3-q8_0.gguf`,
  `634,553,760` bytes), widen `chunk_vec` to native `float[1024] distance_metric=cosine`, and raise
  the embedding sidecar batch ceiling to 2,048 tokens.

## Decision Outcome

Chosen option: adopt `BAAI/bge-m3` (`ggml-org/bge-m3-Q8_0-GGUF` rev
`9eba04c5d75ba5a1595e45de734d36bef4e5cb98`, `bge-m3-q8_0.gguf`, MIT licence), superseding
[ADR-0019](ADR-0019-keyword-search-until-a-permissive-embedding-model-is-pinned.md).

- **Licence clearance:** `BAAI/bge-m3` and `ggml-org/bge-m3-Q8_0-GGUF` are MIT-licensed, clearing
  [ADR-0011](ADR-0011-model-and-data-licences.md) and `deny.toml`'s permissive allow-list without
  flow-down terms or counsel review.
- **Manifest pin:** `crates/kotev-ai/src/manifest.rs` pins `ModelRole::Embedding` to
  `bge-m3-q8_0.gguf` (`634,553,760` bytes, SHA-256
  `aa473d51f451a22f0fcf39ba3330c14bed38a385712b1113440f69df4047a173`).
- **Native 1,024-dimensional cosine index:** Forward-only migration
  `crates/kotev-store/migrations/0013_bge_m3_vectors.sql` recreates `chunk_vec` as
  `vec0(embedding float[1024] distance_metric=cosine)`, and `EMBEDDING_DIM` in
  `crates/kotev-store/src/index.rs` moves from `256` to `1024`. Because no embedding model was
  pinned before this migration, no production 256-dim embeddings exist to preserve.
- **Sidecar batch ceiling for non-causal encoder chunks:** `llama_server_args` in
  `crates/kotev-ai/src/llama.rs` passes `--embeddings --ubatch-size 2048 --batch-size 2048` for
  `ModelRole::Embedding`. Empirical testing against `llama-server b13501` proved that dense
  `1,200`-character chunks (`MAX_CHUNK_CHARS`, 640 XLM-R tokens) fail with HTTP `400` under
  `llama-server`'s default `512`-token physical micro-batch size and succeed at `2,048`.
- **Dense CLS head + FTS5 hybrid fusion:** `ggml-org/bge-m3-Q8_0-GGUF` encodes BGE-M3's native
  `CLS` pooling in its GGUF metadata (verified bit-for-bit identical to `--pooling cls`, L2 norm
  `1.0`). `llama-server` supplies the 1,024-dimensional dense vector; SQLite FTS5 supplies exact
  lexical/BM25 matching, combined by Reciprocal Rank Fusion (`RRF_K = 60`) in
  `kotev_heritage::hybrid_search`.
- **Single-laptop CPU benchmark (2026-12-19, Intel Core i7-1355U, `nproc = 12`, 15 GiB RAM,
  `llama-server b13501`, alternating 5 repeats per side, load average `1.09` to `1.87`, `0`
  errors, HTTP `401` on unauthenticated calls):**
  - RSS `770.3-778.2 MiB` (`0.75-0.76 GiB`), model load `1.01-1.11 s`.
  - Single-query embedding latency: `64.37 ms` median (range `62.10-83.70 ms`) with shipped
    `llama_server_args` (`--embeddings --ubatch-size 2048 --batch-size 2048`) versus `72.45 ms`
    median (range `64.06-93.32 ms`) with `-t 8 -tb 10 -c 2048` (not yet wired into
    `llama_server_args`; overlapping ranges show no measurable difference). Query embedding uses
    `~64 ms` of the 1-second p95 search budget. On 2026-12-24 the 200,000-chunk vector scan p95
    was `397 ms` in release (one run) with a 1 GiB store page cache.
  - 8-chunk batch indexing (`199` tokens/batch): `757.45 ms` median (range `745.36-786.10 ms`,
    `10.56 chunks/s`, `262.7 tok/s`) with shipped args versus `609.09 ms` median (range
    `594.15-612.27 ms`, `13.13 chunks/s`, `326.7 tok/s`, `1.24x` faster) with `-t 8 -tb 10 -c
    2048`.
  - Measured limiter (dedicated non-reported 12 s batch profile): CPU-compute-bound at `782.0%`
    median CPU (range `697.4-813.3%`), P-cores `2,868.9 MHz` median, E-cores `2,232.2 MHz` median,
    package temperature `85.0°C` median (range `79.0-93.0°C`).
  - Multilingual semantic retrieval verified end-to-end in Rust across paraphrased English and
    cross-lingual French queries where FTS5 returns zero keyword hits.

## Consequences

- Good, because KotevIQ's embedding model is now permissively licensed (MIT), SHA-256-pinned,
  multilingual (100+ languages covering English, French, Arabic and Portuguese), and verified live
  against `llama-server`, `kotev-store` and `kotev-heritage`.
- Good, because `AIR-07` is no longer blocked on a non-permissive embedding model licence.
- Neutral, because storing `float[1024]` takes `4 KiB` per chunk (`781.25 MiB` at 200,000 chunks,
  `819.2 MB` decimal) instead of `1 KiB` at 256 dimensions (`195.31 MiB`). This fits desktop disk
  budgets while preserving full BGE-M3 accuracy, though brute-force `sqlite-vec` scan latency over
  `781.25 MiB` inside encrypted SQLCipher needs a 1 GiB page cache so a warm scan stays under
  the 1-second p95 budget.
  [ADR-0095](ADR-0095-a-short-code-chooses-which-passages-a-search-by-meaning-compares.md) ended the full scan and
  that cache on 30 December 2026.
- Bad, because `llama-server` exposes only BGE-M3's dense vector head (not its sparse or ColBERT
  heads); exact lexical retrieval continues to rely on SQLite FTS5 + RRF.
- Revisit if the remaining 8 GB and 32 GB reference laptops uncover indexing CPU or memory limits.

## Confirmation

- `the_manifest_covers_each_tier_and_the_embedding_model_with_a_licence` and
  `the_sidecar_listens_on_loopback_at_the_given_port_and_serves_the_verified_model` in
  `crates/kotev-ai/tests/manifest.rs` pin `bge-m3-q8_0.gguf`, its MIT licence, SHA-256, byte size
  and embedding batch arguments.
- `every_earlier_version_migrates_to_the_latest_schema`,
  `migration_0013_rebuilds_chunk_vec_and_delete_trigger_survives_for_pre_existing_chunks`,
  `an_embedding_of_the_wrong_width_or_not_finite_is_refused` and
  `vector_search_uses_cosine_distance_invariant_to_vector_magnitude` in `crates/kotev-store/`
  verify migration `0013` and 1,024-dimensional cosine search.
- `uc_04_hybrid_search_runs_over_the_real_1024_dim_cosine_store_and_fuses_keyword_and_semantic_hits`
  and the opt-in `live_bge_m3_end_to_end_semantic_and_multilingual_hybrid_search` test in
  `crates/kotev-heritage/tests/store_hybrid.rs` verify end-to-end hybrid search.
