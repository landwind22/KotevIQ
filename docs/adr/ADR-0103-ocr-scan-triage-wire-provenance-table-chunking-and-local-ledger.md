---
status: accepted
date: 2027-01-01
decision-makers: AI agent, for the repository owner to review
---

# Add scan/garble triage, wire provenance v2, table-aware chunking, and a local OCR ledger

## Context and Problem Statement

Stage 1 ([ADR-0102](ADR-0102-worker-model-verification-network-denial-and-compute-arbiter.md))
closed runtime model tampering, worker socket isolation, and local RAM arbitration. Stage 2 closes
four remaining provenance, parsing, and search-fidelity gaps identified in the local-first OCR
audit:

1. **Garbled PDF text layers escaped OCR routing.** `_is_scan` only counted visible character count
   and image coverage, so broken ToUnicode/CID text layers (`(cid:123)`, `U+FFFD`, control chars)
   skipped full-page OCR and indexed unreadable gibberish.
2. **No per-page OCR confidence, block bounding boxes, or source-crop RPC.** `parse.result.json`
   carried only a boolean `ocr_used` per page and no provenance digest, character offsets, or
   region crop endpoint for human verification against the original scan.
3. **Markdown tables were flattened across rows during Heritage chunking.** `chunking.rs` joined
   every consecutive non-empty line with `" "` and split oversized tables mid-row without repeating
   table headers. Standalone image extensions (`.png`, `.jpg`, `.jpeg`, `.tif`, `.tiff`) were
   also missing from `indexer.rs`'s `SUPPORTED_EXTENSIONS`.
4. **No local OCR provenance ledger or audit record.** SQLCipher did not record per-chunk or
   per-page OCR confidence, `page_kind`, `blocks_json`, or parser/model manifest digests, and did
   not emit a tamper-evident `OcrRunCompleted` audit entry on tender ingestion with provenance.

## Considered Options

- **Option A — Keep boolean `ocr_used` and flat prose chunking:** loses per-page confidence, table
  header context, source crop verification, and reconstructability of which model read a tender.
- **Option B — Store raw rendered page PNG images permanently in SQLCipher:** inflates encrypted database
  size unnecessarily and complicates `C-15` shredding.
- **Option C — Pure-Python scan/garble triage, additive wire schema v2 with on-demand bounded
  `render_crop`, header-repeating table chunking, and Migration `0036` local ledger:** preserves
  strict local-first privacy, zero new dependencies, small SQLCipher footprint, and full
  reconstructability.

## Decision Outcome

Chosen option: **Option C**.

1. **Scan and garbled-text triage (`worker/kotev_worker/scan_triage.py`, `ocr.py`,
   `kotev-worker.spec`).**
   - `classify_page_metrics` classifies each PDF page as `native`, `scan`, or `garbled_text`
     (`STAMP_CHARS = 200`, `SCAN_COVER = 0.5`, `GARBLE_MIN_CHARS = 20`, `GARBLE_THRESHOLD = 0.15`),
     routing both `scan` and `garbled_text` pages to full-page OCR.
   - `ocr.py` adds `single_confidence_percent` and `min_confidence_percent` alongside
     `confidence_percent`. `kotev-worker.spec` bundles `kotev_worker.scan_triage`.
2. **Additive wire schema v2 & on-demand `render_crop` RPC (`worker/schema/*.json`,
   `worker/kotev_worker/{parse,docling_backend,rpc}.py`, `crates/kotev-app/src/ports.rs`,
   `crates/kotev-worker-client/src/{wire,client,lib}.rs`).**
   - `parse.result.json` adds optional `ocr_provenance` (`engine`, `model_manifest_sha256`,
     `languages`, `pages_ocr`, `mean_confidence`, `min_confidence`), per-page `ocr_confidence`
     and `page_kind`, and bounded `blocks` (`<= 2,000` per page with `kind`, `char_start`,
     `char_end`, normalized `[0, 1]` top-left `bbox` stored as basis points `0..=10_000` in Rust,
     and `confidence`).
   - `render_crop` validates `page`, non-degenerate `[x0, y0, x1, y1]`, and `max_width`
     (`64..=1600`), renders locally from PDFs (`pypdfium2` at 150 DPI clamped to
     `MAX_IMAGE_PIXELS`) or standalone images, encodes PNG (`<= 2 MiB` checked on both worker and
     Rust client, `<= 1600x2400`), checks magic bytes, `IHDR` dimensions, and SHA-256 on the Rust
     client (`document_timeout`), and never logs or transmits paths or bytes.
   - `builtin.py` forwards `ocr_confidence`, `page_kind`, and `blocks` for `.zip` pack members and
     merges member `ocr_provenance` across the pack.
3. **Table-aware Heritage chunking & image indexing (`crates/kotev-heritage/src/chunking.rs`,
   `apps/desktop/src-tauri/src/indexer.rs`).**
   - Detects GFM Markdown pipe tables (header + separator row + consecutive `|...` rows), preserves
     `\n` row boundaries, splits oversized tables strictly on row boundaries while repeating the
     header and separator on every continuation chunk (`goes_on = true`, with exact char splitting
     preserving `\n` and spaces if a header-only table or single row plus header exceeds
     `MAX_CHUNK_CHARS`), and propagates `ocr_used` and `ocr_confidence`.
   - Adds `png`, `jpg`, `jpeg`, `tif`, and `tiff` to `SUPPORTED_EXTENSIONS` in `indexer.rs` and
     persists linked `ocr_run` rows atomically via `Store::index_files_batch_with_ocr`.
4. **Migration `0036`, `C-15` shred purge, and `C-14` `OcrRunCompleted`
   (`crates/kotev-store/migrations/0036_ocr_provenance.sql`,
   `crates/kotev-store/src/{migrate,work_pack,archive,index,shred,lib}.rs`,
   `crates/kotev-app/src/service.rs`, `apps/desktop/src-tauri/src/app.rs`).**
   - Adds `ocr_used`/`ocr_confidence` to `chunk`, `ocr_used`/`ocr_confidence`/`page_kind`/
     `blocks_json` to `tender_page`, and creates local-only table `ocr_run` (`ON DELETE CASCADE`
     on `source_file_id`). None of these columns or tables sync.
   - `shred::purge` deletes `ocr_run` rows for shredded tenders, and `Store::record_ocr_run` /
     `Store::index_files_batch_with_ocr` refuse tenders carrying a shred tombstone.
   - `WorkPackService::add_document` and `Store::commit` commit `StoredTenderPage` provenance,
     optional `TenderOcrRun` (whenever `parsed.ocr_provenance` is present), and the hash-chained
     `OcrRunCompleted` audit entry in one `BEGIN IMMEDIATE` transaction, hashing only IDs, SHA-256
     digests, engine/manifest metadata, languages, page counts, and confidence aggregates (zero
     file paths or document text).

## Consequences

- Good, because broken PDF text layers route to OCR automatically, every tender page and heritage
  chunk carries reconstructable provenance and table structure, and human-review crops render on
  demand without storing bloated images in SQLCipher.
- Good, because `C-15` shred deletes both `tender_page` blocks and `ocr_run` rows while `C-14`
  audit entries chain OCR metadata without exposing paths or content.
- Neutral, because critical-field look-alike extraction flags (`0/O`, `1/I/l`), persisting
  `Extraction.review`, Source Crop Inspector UI, and worker-backed `kotev-eval --worker` remain
  sequenced into Stages 3–4.

## Confirmation

- `test_scan_triage_classifies_native_scan_and_garbled_pages`
- `test_ocr_single_and_min_confidence_helpers`
- `test_page_builder_tracks_exact_char_offsets_and_block_cap`
- `test_parse_result_v2_fields_conform_to_schema`
- `test_normalized_bbox_handles_bottom_left_and_top_left_origins`
- `test_render_crop_and_rpc_dispatch`
- `contract_rust_wire_types_and_result_schemas_accept_the_same_shapes`
- `markdown_tables_keep_rows_repeat_headers_and_propagate_ocr_metadata`
- `migration_0036_adds_ocr_provenance_and_preserves_existing_chunks`
- `fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key`
- `c_14_scanned_tender_ingest_records_ocr_provenance_ledger_and_audit_entry`
- `index_files_batch_with_ocr_replaces_stale_ocr_run_on_reindex`
