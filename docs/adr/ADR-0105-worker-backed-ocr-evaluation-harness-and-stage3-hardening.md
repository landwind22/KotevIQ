---
status: accepted
date: 2027-01-01
decision-makers: AI agent, for the repository owner to review
---

# Add worker-backed OCR evaluation harness (`kotev-eval --worker`) and Stage 3 hardening

## Context and Problem Statement

Stage 3 ([ADR-0104](ADR-0104-critical-field-lookalike-detection-review-persistence-and-source-crop-ui.md))
delivered critical-field look-alike detection, Migration `0037` local review/source-path storage,
hash-verified `render_source_crop` IPC, and Heritage scan provenance badges. Two gaps remained
before evaluating real pilot tenders (`G-06`) and deciding whether Stage 5 (pure-ONNX
PP-StructureV3 + opt-in VLM escalation) is warranted:

1. **`kotev-eval` only read pre-extracted `.txt` page directories.** It could not run raw PDF,
   image, or Markdown tender files through the local Python worker (`kotev-worker-client`), verify
   reconstructed Markdown BOQ table rows, measure critical-field character fidelity under OCR
   corruption, or verify whether corrupted values triggered `critical_field_lookalike` /
   `low_ocr_confidence`.
2. **Stage 3's `pstack` v2 audit logged eight small hardening items** (scoping
   `tender_page_provenance` by `tender_id`, `char_start <= char_end` validation on stored blocks,
   lazy `PageText::new`, checking `runs_the_bid()` before `open_source` in `render_source_crop`,
   propagating `serialize_page_blocks` errors, excluding `\n` when `find_char_span` ends on a
   `LineEndHyphen`, asserting `aria-disabled`, and catching duplicate commands in
   `check-capabilities.mjs`).

## Considered Options

- **Option A — Run OCR evaluation inside a standalone Python script:** forks extraction,
  sectionalising, look-alike detection, and blind-protocol scoring away from the Rust engine.
- **Option B — Extend `kotev-eval` directly with `kotev-worker-client` (`--worker` /
  `--worker-bin`):** reuses the exact local worker protocol, strict path containment, domain
  events, sectionaliser, and privacy-safe reporting (identifiers and numbers only).

## Decision Outcome

Chosen option: **Option B**, paired with the eight Stage 3 hardening items.

1. **File-backed golden documents and `[[table_check]]` (`eval/src/golden.rs`, `eval/Cargo.toml`).**
   - Adds internal workspace dependency `kotev-eval -> kotev-worker-client` (zero new external
     crates, zero network libraries).
   - Extends `[[document]]` with optional `file = "<relative path>"` (rejecting absolute paths,
     `..`, symlinks escaping the tender folder, `ocr_pages` combined with `file`, missing worker,
     password-protected PDFs, and empty page lists).
   - Skips `QuoteNotOnPage` strictly for `file = "..."` documents so OCR character errors are
     measured rather than aborting evaluation with exit code `2`.
   - Adds `[[table_check]]` rows (`id`, `document`, `page`, `cells`) to assert exact Markdown
     pipe-table row reconstruction without emitting table text in reports.
2. **OCR, critical-field, look-alike catch, and table metrics (`eval/src/score.rs`, `run.rs`,
   `lib.rs`, `main.rs`).**
   - `Extracted` carries `review_reasons` from `Extraction` (critical fields are detected directly
     on `reference.quote` during OCR evaluation).
   - Adds `OcrEvalMetrics` (`pages_total`, `pages_ocr`, `pages_unreadable`, weighted
     `mean_ocr_confidence`, `min_ocr_confidence`, `critical_fields`,
     `lookalike_corrupted_caught`, `table_rows`, `missed_table_checks`) to `TenderScore` and
     `Report` (`overall_ocr`), skipping serialization when a tender has no file/OCR/table data.
   - Uses look-alike normalization (`O`/`o -> 0`, `I`/`l -> 1`) strictly to pair corrupted clauses
     for OCR diagnostics — never relaxing `score::matches` or gated `mandatory_recall`.
   - Adds `EvalConfig` + `evaluate_with_config`, `--worker`, `--worker-bin`, `--worker-timeout-secs`,
     and `CountingParser` printing `kotev-eval: worker docs=... pages=... ocr_pages=... errors=...
     total_ms=... ms_per_page=...`.
3. **Real Docling EPC scan benchmark & Stage 3 hardening.**
   - Adds `photocopy_scan` and `borderless_table_pdf` in `worker/tests/pdf_samples.py` and
     `test_stage4_epc_degraded_scans_tables_critical_fields_and_timing` in
     `worker/tests/test_docling.py` (executed in `ci/read-pdfs` on Ubuntu 24.04 & Windows 2025).
   - Exercises `WorkerClient` subprocess transport against a Python stub returning a dynamically
     hashed 1×1 PNG in `pilot_vertical_slice.rs` (real Docling `render_crop` runs in
     `test_stage4_epc_degraded_scans_tables_critical_fields_and_timing`).
   - Closes all eight Stage 3 non-blocking hardening notes across `archive.rs`, `app.rs`, `views.rs`,
     `text.rs`, `SourceDrawer.test.tsx`, and `scripts/check-capabilities.mjs`.

## Consequences

- Good, because real and synthetic PDF/image tenders can now be evaluated end-to-end through the
  exact local worker and Rust engine before Stage 5 model decisions.
- Good, because JSON reports remain strictly free of tender prose, table cells, and file paths.
- Neutral, because `G-06` (real client pilot tenders) and `G-19` (8/32 GiB laptops) remain
  external prerequisites for pilot accuracy claims.

## Confirmation

- `fake_ocr_parser_scores_critical_field_accuracy_lookalike_catch_and_table_fidelity`
- `file_backed_golden_rejects_path_traversal_missing_worker_and_ocr_pages_conflict`
- `cli_worker_flag_parses_markdown_tender_and_reports_table_and_timing` (executes against real worker when `KOTEV_WORKER` or the local worker virtual environment is present; prints `SKIPPED` otherwise)
- `cli_refuses_invalid_worker_bin_and_zero_worker_timeout`
- `test_stage4_epc_degraded_scans_tables_critical_fields_and_timing`
- `stage3_persists_extraction_review_and_critical_fields_into_source_page_and_enforces_c_11_on_crop`
- `find_char_span_maps_canonical_quotes_back_to_raw_multiline_and_hyphenated_offsets`
- `SourceDrawer.test.tsx` (`ignores duplicate crop clicks while a render is in flight and exposes aria-busy`)
- `scripts/check-capabilities.test.mjs` (`duplicate commands masquerading as matching length are reported`)
