---
status: accepted
date: 2027-01-02
decision-makers: AI agent, for the repository owner to review
---

# Superseded policy detection (`G-39`), worker-backed draft quoting (`G-35`), and OCR CI metric output

## Context and Problem Statement

After Stages 0–4 ([ADR-0101](ADR-0101-bounded-clause-vector-cache-and-unified-doc-kind-gating.md)–[ADR-0105](ADR-0105-worker-backed-ocr-evaluation-harness-and-stage3-hardening.md))
landed on `main` (`6889b8ca`), three concrete engineering gaps remained ahead of Stage 5 model
decisions:

1. **Printed OCR point metrics were suppressed in CI.** `ci/read-pdfs` ran `pytest -q`, hiding the
   `stage4_ocr:` stdout line (`s_per_page`, `clean_word_ret`, `photocopy_word_ret`,
   `critical_exact`, `ruled_hit`, `borderless_tokens`) on passing runs.
2. **Heritage Search never flagged superseded policies (`G-39`, FR-13).** `reuse::judge` passed
   `superseded: false` unconditionally, so older and newer versions of the same policy looked alike.
3. **Final Polish and Change Trace could not quote Word or PDF drafts (`G-35`, UC-08).**
   `DraftContent::of` treated `.docx`, `.pdf`, `.xlsx`, `.pptx`, and scanned image drafts as opaque
   binary files, leaving `unread_drafts` populated and `LeadPassage::File` in the trace.

## Considered Options

- **Option A — Leave `G-35` and `G-39` open until Stage 5:** keeps real-tender review blind to older
  policy revisions and Word/PDF section drafts, and leaves Stage 4 OCR point metrics unprinted.
- **Option B — Close all three with pure local rules, ephemeral worker staging, and `-rP` in CI:**
  zero new external dependencies, zero schema migrations, zero network calls, strict `C-11` / `C-15`
  / `C-19` / `FR-74` compliance.

## Decision Outcome

Chosen option: **Option B**.

1. **CI OCR metric visibility (`.github/workflows/ci.yml`).**
   - Updates `jobs.read-pdfs` step `Read PDFs` from `pytest -q` to `pytest -q -rP` so passing
     `stage4_ocr:` metrics appear in both Ubuntu 24.04 and Windows 2025 logs.
2. **Superseded policy detection (`G-39`, `FR-13`).**
   - Adds `PolicyFile`, `is_policy_file_name`, `policy_topic_key`, and `superseded_policy_files` in
     `crates/kotev-heritage/src/validity.rs` (preserving existing `PolicyVersion` and
     `superseded_policies` APIs).
   - Parses English and French policy keywords (`policy`/`policies`/`politique`/`politiques`/
     `charte`/`chartes`), file extensions (excluding `.zip`), dates (`YYYY-MM-DD`, `YYYY-MM`,
     `YYYY`), and version/revision tokens (`v`/`ver`/`rev`/`rév`/`révision`/`ed`/`edition`/
     `édition`, including dotted abbreviations like `rév.` and never consuming 4-digit years or
     `YYYY.MM` dates as version numbers) while guarding EPC standards edition numbers (`ISO 2022`,
     `ISO 9001-2015`, `ASME B16.5-2020`, `ISO/IEC 27001-2022`, uppercase `EN` only so French `"en"`
     stays a preposition) against misinterpretation as policy issue years.
   - Scopes bare one-word titles (such as `Policy.pdf`), `Ownership::NotOurs`, and
     `Ownership::Unknown` files by an opaque parent-folder SHA-256 hash
     (`IndexedPolicyFile.parent_hash`, never exposing raw paths per `C-19`), so cross-folder
     comparison applies only to `Ownership::Ours`.
   - Enforces strict non-false-positive rules: same ownership (`NotOurs` never supersedes `Ours`),
     distinct `content_hash` (identical copies never supersede each other), precision-safe date
     ordering (indeterminate same-year dates without comparable versions never flag), and
     version-number tie-breaking only when dates do not strictly order the pair.
   - Adds `Store::policy_files` and `Store::file_chunk_texts` in `crates/kotev-store/src/index.rs`,
     fast-path `App::superseded_policy_files` in `apps/desktop/src-tauri/src/reuse.rs` (zero extra
     queries on non-policy searches; resolves ownership and stated dates for candidate newer
     policies outside top-20 hits; filters returned IDs to `hit_policy_ids`), wires
     `"superseded_policy"` in `views.rs` and `apps/desktop/src/bindings/schema.ts`, and adds EN/FR
     labels in `en.json` and `fr.json`.
3. **Worker-backed Word/PDF/Office/image draft quoting (`G-35`, `UC-08`).**
   - Adds RAII `StagedTempFile`, `stage_private_file` (on Unix: `0o700` dirs tightened via
     `open_private_dir` + `fchmod` after `O_NOFOLLOW`, retrying once on concurrent `NotFound`;
     exclusive `O_NOFOLLOW` `0o600` file), and `purge_private_dir` in
     `apps/desktop/src-tauri/src/files.rs`.
   - Adds epoch-guarded, byte- and count-bounded LRU `DraftTextCache` (`MAX_CACHED_DRAFTS = 32`,
     `MAX_DRAFT_CACHE_BYTES = 16 MiB`, `zeroize::Zeroizing<String>` entries, keyed by
     `(WorkpackId, VersionId, Sha256Hex)`) and `App::extract_draft_text` (`MAX_DRAFT_PARSE_BYTES =
     32 MiB`, allowlisted extensions `docx`/`pdf`/`xlsx`/`pptx`/`png`/`jpg`, respects
     `generation_conflicts_with_worker()`, per-workpack opaque UUID staging under
     `draft-staging/<workpack_id>/` removed immediately on `Drop`) in
     `apps/desktop/src-tauri/src/app.rs`.
   - Purges `DraftTextCache` and `draft-staging/` on passcode lock (`seal_locked_store`, clearing
     both before and after `seal_connection`, `FR-74`) and startup (`prepare_data_dir`), and purges
     only `draft-staging/<workpack_id>/` on tender shred (`clear_shredded`, `C-15`). Re-checks
     `!is_sealed()`, fail-closed `matches!(self.store.shredded(tender_id), Ok(None))`, and cache
     `epoch` before inserting after `worker.parse`.
   - Releases `bid_text` before calling `final_polish` in `decide_suggestion`, `take_back_suggestion`,
     and `release_bid`.
   - Updates `LatestDraft.version_id` and `App::draft_texts` in `bid_pack.rs` (making `sha256_of`
     `pub(crate)`) and `Leads::passage` in `change_trace.rs`.

## Consequences

- Good, because `ci/read-pdfs` logs expose exact `stage4_ocr:` accuracy and latency metrics on both
  OSes to inform Stage 5 model evaluation.
- Good, because older local policy revisions are flagged reliably in EN and FR without leaking
  paths or producing cross-ownership / standards-edition false positives.
- Good, because Final Polish and Change Trace quote `.docx`, `.pdf`, `.xlsx`, `.pptx`, and image
  drafts locally via the worker with zero leftover temp files and full lock/shred cleanup.
- Neutral, because `G-38` (portable Authority decision trail) and `G-23` (French window codes)
  remain for Phases 2–3, and `G-06` (real client pilot tenders) remains owner-blocked.

## Confirmation

- `fr_13_superseded_policy_files_marks_older_dated_versioned_and_french_policies`
- `fr_13_standards_edition_years_stay_in_policy_topic_key`
- `fr_13_heritage_search_marks_older_policy_version_as_superseded`
- `uc_08_a_word_or_pdf_draft_is_quoted_via_the_worker_and_staged_files_are_removed`
- `fr_74_and_c_15_draft_text_cache_enforces_epoch_byte_cap_and_lru_eviction`
- `apps/desktop/src/shared/heritage-hit.test.tsx` (`renders superseded_policy age badge in English and passes axe checks`, `renders superseded_policy age badge in French and passes axe checks`)
- `ci/read-pdfs (ubuntu-24.04)` and `ci/read-pdfs (windows-2025)` with `-rP` printing `stage4_ocr:` metrics
