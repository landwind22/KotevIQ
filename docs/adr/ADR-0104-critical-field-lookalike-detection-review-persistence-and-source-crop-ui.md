---
status: accepted
date: 2027-01-01
decision-makers: AI agent, for the repository owner to review
---

# Add critical-field look-alike detection, local review persistence, source crop inspection, and scan provenance badges

## Context and Problem Statement

Stage 2 ([ADR-0103](ADR-0103-ocr-scan-triage-wire-provenance-table-chunking-and-local-ledger.md))
introduced scan/garble triage, wire schema v2 provenance, header-repeating table chunking, an
on-demand `render_crop` worker RPC, and the local Migration `0036` OCR run ledger. Three
human-review gaps remained before bid teams could safely inspect scanned tenders and reused past
bids:

1. **OCR look-alike characters and low-confidence pages were not flagged on critical fields.**
   `kotev-sectionalizer` capped OCR pages at `Confidence::Medium` without inspecting per-page
   `ocr_confidence` or scanning extracted clauses for look-alike substitutions (`0/O`, `1/I/l`)
   in EPC standard codes, part numbers, monetary amounts, percentages, quantities, and dates.
2. **Extraction review metadata and local tender paths were discarded at ingest.** `Extraction.review`
   was dropped after extraction, so `SourceDrawer` could not tell reviewers why a clause needed
   verification or which original file on the PC matched the ingested document hash to render an
   on-demand crop.
3. **Desktop UI lacked a source crop inspector and Heritage scan provenance badges.** Neither
   `SourceDrawer` nor `HeritageHitRow` surfaced per-page OCR confidence, review-reason chips,
   critical-field look-alike warnings, or an in-drawer crop viewer bound by `C-11` and `C-19`.

## Considered Options

- **Option A — Re-run OCR heuristics only in the browser UI:** misses deterministic Rust
  `Extraction.review` persistence, leaks classification rules across languages, and cannot enforce
  `C-11`/`C-19` path isolation.
- **Option B — Store rendered PNG crops in SQLCipher or sync review tables in Work Packs:** bloats
  encrypted storage and risks leaking local filesystem paths across PCs.
- **Option C — Deterministic Rust critical-field detector, Migration `0037` local-only tables,
  hash-verified `render_source_crop` IPC command, and accessible EN/FR review UI:** keeps all paths
  and crop bytes strictly local, preserves `C-11`/`C-15`/`C-19`, and adds zero new dependencies.

## Decision Outcome

Chosen option: **Option C**.

1. **Critical-field & OCR look-alike detector (`crates/kotev-sectionalizer/src/critical_fields.rs`,
   `candidates.rs`, `classify.rs`, `extract.rs`).**
   - Memoized linear-time (`O(n)`), regex-free `detect_critical_fields` extracts
     `part_or_standard_code`, `monetary_or_percentage`, `quantity_or_unit`, and `date_or_deadline`
     spans with exact Unicode offsets (capped at `MAX_CRITICAL_FIELDS_PER_CLAUSE = 32`), preserving
     clean codes (`ISO 45001`, `API 5L-X65`, `ASME B16.5`, `316L`, `DN300`) while flagging corrupted
     prefixes (`IS0`, `1SO`, `lSO`, `A5ME`, etc.) and numeric `O`/`o`/`I`/`l` look-alikes
     (`PT-O451`, `LOT-I2`, `DN1OO`, `USD 5,OOO`, `1O%`, `1OO mm`, `25/O3/2027`).
   - `Candidate` carries per-page `ocr_confidence`. `ReviewReason` gains `LowOcrConfidence`
     (`< 85%`) and `CriticalFieldLookalike` (both capped at `Confidence::Low`), plus
     `as_str`/`parse` across all 15 reasons. `Extraction` exposes `critical_fields`.
2. **Migration `0037`, atomic persistence, and `C-15` shred
   (`crates/kotev-store/migrations/0037_extraction_review_and_source_path.sql`,
   `crates/kotev-app/src/{ports,service}.rs`, `crates/kotev-store/src/{work_pack,archive,offers,shred}.rs`,
   `apps/desktop/src-tauri/src/{app,operations}.rs`).**
   - Adds local-only non-sync tables `requirement_review` (composite `PRIMARY KEY (tender_id, req_id)`
     with index `(tender_id, doc_id)`) and `tender_source_path` (composite `PRIMARY KEY (tender_id, doc_id)`)
     matching `project.rs` decoy Work Pack isolation, with no foreign key to rebuilt read-model
     `requirement` rows so event replay never wipes review state.
   - `WorkPackService::add_document` accepts `LocalDocumentArtifacts` and commits `DocumentAdded`,
     `RequirementsExtracted`, `tender_page`, `ocr_run`, `requirement_review` (filtered strictly to
     emitted `event.requirements`), `tender_source_path`, and `OcrRunCompleted` atomically inside
     one `BEGIN IMMEDIATE` transaction. `serialize_critical_fields` returns `Result<String, AppError>`
     instead of falling back silently.
   - `shred::purge` deletes both `requirement_review` and `tender_source_path` rows for shredded
     tenders and scrubs them from decrypted SQLCipher pages (`C-15`).
3. **Hash-verified `render_source_crop` command and `C-11`/`C-19` isolation
   (`apps/desktop/src-tauri/src/{views,shell}.rs`, `crates/kotev-sectionalizer/src/text.rs`,
   `apps/desktop/isolation/index.js`).**
   - `SourcePageView` exposes `page_kind`, `page_ocr_used`, `page_ocr_confidence`, and
     `can_render_crop`; `SourceClauseView` exposes `review_reasons`, `critical_fields`, and
     `crop_bbox` (computed from stored `blocks_json` spans via `PageText::find_char_span`, mapping
     C-03 canonicalized quotes back to raw multi-line/hyphenated Unicode offsets). Malformed
     `blocks_json` or `critical_fields_json` fails closed with `ErrorCode::Corrupt`. Department Leads
     receive their own clauses' `review_reasons`/`critical_fields` while `page_text`, `page_kind`,
     `page_ocr_*`, `can_render_crop`, `crop_bbox`, and `render_source_crop` remain restricted to
     Authority / Bid Manager (`C-11`).
   - `render_source_crop` accepts no filesystem path (`C-19`), validates `bbox` and `max_width`
     (`64..=1600`) in both the Tauri isolation script and Rust, resolves candidate paths strictly
     from `tender_id`-scoped `tender_source_path` or `source_file` hash matches, and verifies
     SHA-256 via streaming `O(1)`-RAM file hashing before and after invoking the worker (returning
     `Conflict` on modification).
4. **Source Crop Inspector UI & Heritage scan provenance badges
   (`apps/desktop/src/shared/ui/SourceDrawer.tsx`, `apps/desktop/src/shared/heritage-hit.tsx`,
   `apps/desktop/src/bindings/*`, `apps/desktop/src/shared/i18n/{en,fr}.json`).**
   - `SourceDrawer` renders page provenance, review-reason chips, monospace critical-field badges
     with `Check 0/O, 1/I` warnings, always-mounted WCAG 4.1.3 `StatusRegion`/`InlineAlert` live
     regions, duplicate-click guards (`aria-busy`/`aria-disabled`), and an inline crop inspector
     (`data:image/png;base64,...`, dimensions, short SHA-256, `Fit` / `100%` toggle, `Close crop`,
     typed error alerts, stale response cancellation).
   - `HeritageHitRow` displays OCR provenance chips and a low-confidence verification hint on
     scanned hits (`< 85%`) alongside existing ADR-0092 reuse-hold controls.
   - All strings are translated in English and French obeying NBSP and curly-apostrophe rules.

## Consequences

- Good, because reviewers immediately see low-confidence OCR pages, look-alike critical values,
  and hash-verified original scan crops without leaving the app or exposing filesystem paths.
- Good, because `C-11`, `C-15`, and `C-19` hold across both backend commands and the Tauri
  isolation frame.
- Neutral, because worker-backed end-to-end evaluation (`kotev-eval --worker`) and real pilot
  tender measurements remain sequenced into Stage 4 (`G-06`, `G-19`).

## Confirmation

- `detects_clean_epc_codes_without_false_lookalike_flags`
- `detects_ocr_lookalike_codes_amounts_quantities_and_dates_with_exact_offsets`
- `detects_part_code_after_lowercase_prefix_and_handles_adversarial_inputs_in_linear_time`
- `find_char_span_maps_canonical_quotes_back_to_raw_multiline_and_hyphenated_offsets`
- `classify_and_extract_flag_low_ocr_confidence_and_lookalikes`
- `migration_0037_adds_requirement_review_and_tender_source_path`
- `fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key`
- `stage3_persists_extraction_review_and_critical_fields_into_source_page_and_enforces_c_11_on_crop`
- `asi09_the_shell_opens_a_cited_source_page_in_one_click`
- `SourceDrawer.test.tsx` (`shows provenance, look-alike flags, and renders/toggles/closes a local source crop cleanly`)
- `SourceDrawer.test.tsx` (`ignores duplicate crop clicks while a render is in flight and exposes aria-busy`)
- `heritage-hit.test.tsx` (`warns with verification hint on low-confidence scans and passes axe checks`)
- `isolation.test.ts` (`c_19_reroutes_a_call_that_carries_a_path_or_an_unknown_argument`)
- `contract.test.ts` (`c_11_refuses_open_source_for_another_departments_page_from_a_department_lead`)
