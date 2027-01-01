---
status: accepted
date: 2027-01-01
decision-makers: AI agent, for the repository owner to review
---

# Rotate short codes, pace FolderIndexer work, capture live model RSS, and harden PII detection

## Context and Problem Statement

After [ADR-0095](ADR-0095-a-short-code-chooses-which-passages-a-search-by-meaning-compares.md)
introduced 128-byte sign-bit short codes in `chunk_code`, five performance, recall, observability,
and reliability gaps remained unmeasured or fragile:

1. Raw sign bits collapse on anisotropic dense embeddings where coordinates share a strong mean
   or outlier axes, discarding recall during candidate selection.
2. Background indexing paced only per-file work inside `walk_root` and skipped trailing
   `flush_pending()`, cleanup, and failed embedder requests; fast CI runners also hit 10 ms
   `/proc/self/stat` tick-quantization noise on 35-byte stubs (`23.1%` over printed `0.086 s` wall
   time; 2 integer 10 ms ticks = `0.020 s` CPU, ~`86.5 ms` unrounded).
3. Local model launch flags did not adapt tiers to host RAM, lacked split decode/batch thread
   sizing and quantized KV caching, and recorded desktop process RSS instead of the running
   `llama-server` PID's RSS.
4. The parsing worker lacked explicit BLAS/OpenMP/Docling thread caps, generated unnecessary page
   images during PDF parsing, and used regexes vulnerable to backtracking and missed French
   `U+00A0` / `U+202F` narrow no-break spaces.
5. In `kotev-sectionalizer`, `extra_subjects` tie-breaking risked over-promoting answers that
   still had close rival clauses.

## Considered Options

- Keep raw sign-bit short codes, fixed sleeps, desktop RSS, and unnormalized regexes.
- Close all five gaps together without changing lockfiles or adding external dependencies.
- Introduce new vector-index libraries (HNSW) or external PII services inside the local desktop
  runtime.

## Decision Outcome

Chosen option: close all five gaps in pure Rust and stdlib Python inside the existing dependency
set (PR #30, squash-merged at `72ffe8edb52e2f02109af645b693ff46be14cce4`).

1. **Rotated binary short codes (`crates/kotev-store/src/index.rs`, `crates/kotev-store/src/migrate.rs`).**
   Keep ADR-0095's 128-byte code width and minimum 500-candidate rerank (`FEWEST_CANDIDATES = 500`,
   scaling upward with the requested hit limit). Encode `chunk_code` via deterministic Rademacher
   sign flips followed by a 10-stage Fast Walsh-Hadamard Transform (`rotated_binary_code`).
   Re-encode existing rows in 1,024-row batches during `Migration::Rust` v35
   (`reencode_chunk_codes`); steady-state per-row code width stays 128 bytes, though the
   migration transaction uses temporary journal/page space while rewriting rows.
2. **Continuous background CPU pacing (`apps/desktop/src-tauri/src/indexer.rs`).**
   Track active wall time continuously inside `FolderIndexer` via `FolderIndexer::active_since`
   and `pace_active` under `CpuBudget` (`max_cpu_percent: Some(15)` idle, `None` foreground) with
   25 ms interruptible slices, `Battery`-only discharge pause, late `stop()` checks before and
   inside `embed_sub_batched` and `fill_missing_vectors`, pacing on failed embedder batches before
   breaking, and pacing of trailing flush and cleanup work. Keep `MAX_FILES_PER_PASS` separate from
   `stopped` so file-limit passes still backfill missing vectors. (`forget_files_outside` and
   `tidy_word_index`, called around `index_selected_folders` by the idle entrypoint in
   `apps/desktop/src-tauri/src/app.rs`, sit outside `CpuBudget` pacing.)
3. **RAM-aware local AI launch and atomic server-PID telemetry (`crates/kotev-ai/src/llama.rs`,
   `apps/desktop/src-tauri/src/mode_a.rs`, `apps/desktop/src-tauri/src/app.rs`,
   `apps/desktop/src-tauri/src/analytics.rs`, `apps/desktop/src-tauri/src/shell.rs`).**
   Detect RAM from `/proc/meminfo` on Linux only (`detect_system_ram_bytes`), falling back to
   `Tier::Ram16Gb` on other platforms or on read/parse failure; `Tier::for_ram_bytes` maps
   `< 12 GiB` to `Ram8Gb`, `< 28 GiB` to `Ram16Gb`, and `>= 28 GiB` to `Ram32Gb`.
   Compute `(decode, batch)` threads via `cpu_thread_plan` (`-t 6 -tb 10` on 12 logical CPUs).
   Pass `-ctk q8_0 -ctv q8_0 --cache-reuse 256` with `temperature: 0.0` for generation.
   Store `(url, pid)` atomically in `embedder_url` and `generator_url` via
   `attach_mode_a_with_pids`, capture `server_pid` in `TelemetryGenerator` and
   `TelemetryEmbedder`, and read `/proc/<pid>/status` `VmRSS` on Linux (zero prompts, prose, or
   paths recorded in `ai_telemetry_ring`).
4. **Worker CPU/memory bounds and linear-time PII redaction (`worker/main.py`,
   `worker/kotev_worker/docling_backend.py`, `worker/kotev_worker/pii.py`).**
   Bound BLAS/OpenMP/Docling threads, set `generate_page_images=False`, and call `gc.collect()`
   after parsing. Replace backtracking PII patterns with C-speed ASCII checksum-validated IBAN,
   card (Luhn), French NIR, US SSN, IPv4, and French phone detectors plus `CompositeDetector`.
   Normalize `U+00A0` and `U+202F` to `U+0020` (1-for-1 codepoint offset preserving) at the start
   of `RuleBasedDetector.detect`.
5. **Close-rival tie-breaking (`crates/kotev-sectionalizer/src/matching.rs`).**
   Guard `extra_subjects` tie-breaking with `own_words` across close rivals so answers with
   competing clauses stay `Confidence::Low` instead of promoting a confident wrong match.

## Consequences

- Good, because FWHT rotation restores anisotropic Recall@10 from `26.80%` median (`26.80–27.20%`)
  to `100.00%` and Recall@20 from `27.80%` (`26.00–28.40%`) to `77.20%` (`77.00–77.60%`) across
  5 alternating 20,000-vector narrow-cone seeds (100 reranked), achieves `99.75%` Recall@20 on
  the 3,000-vector test, and reaches `265/400` (`66.25%`) full-corpus Recall@20 at
  `p95 = 177.13 ms` (`median 167.06 ms`, slowest `197.04 ms`) on the single release 200,000-vector
  dense anisotropic benchmark (excluding ~64 ms query embedding).
- Good, because background indexing measures `13.0%` (`0.450 s` CPU / `3.463 s` wall) and `13.1%`
  (`0.470 s` CPU / `3.577 s` wall) locally in debug over 160 × ~5.1 KiB notes (eliminating 10 ms
  tick-quantization flakes on CI), while synthetic `kotev-eval --set full` improved from `75/81`
  (`92.6%`) to `76/81` (`93.8%`, `t03`: `21/26` = `80.8%`, exit 1).
- Good, because `ai_telemetry_ring` reflects actual model-server memory without lock-ordering races
  or prose leakage, and French narrow NBSP PII spans are redacted linearly.
- Neutral, because `Migration::Rust` v35 runs once per pre-existing store in 1,024-row batches.
- Bad, because real 8 GiB / 32 GiB laptops and 10+ real tenders remain unmeasured (`G-19`, `G-06`),
  so end-to-end A/B production speedups remain inconclusive until those runs execute.

## Confirmation

- `rotated_binary_code_beats_raw_sign_bits_on_anisotropic_cone`
- `migration_0035_rotates_existing_short_codes_for_anisotropic_recall`
- `migration_0035_reencodes_more_than_one_batch_of_short_codes`
- `fr_13_rotated_codes_preserve_recall_on_anisotropic_dense_vectors`
- `benchmark_dense_200_000_anisotropic_vectors_recall_and_p95`
- `uc_03_background_indexing_stays_under_twenty_percent_cpu`
- `uc_03_embed_sub_batched_stops_before_next_request_and_backfill_paces_failures`
- `telemetry_generator_and_embedder_record_zero_prose_metrics`
- `proc_status_rss_parser_reads_mib_and_handles_missing_values`
- `test_narrow_no_break_space_french_typography_is_redacted`
