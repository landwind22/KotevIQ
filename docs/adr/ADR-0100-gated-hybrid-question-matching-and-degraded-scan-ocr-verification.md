---
status: accepted
date: 2027-01-01
decision-makers: AI agent, for the repository owner to review
---

# Gate a stateless local-embedding fallback behind hard refusal rules and test degraded French scans

## Context and Problem Statement

After [ADR-0061](ADR-0061-match-a-question-to-its-clause-by-concept-and-word-root-and-leave-embeddings-out.md)
left embeddings out of question-to-clause matching and
[ADR-0099](ADR-0099-rotated-binary-codes-continuous-cpu-pacing-telemetry-and-linear-pii.md)
tightened close-rival tie-breaking, three gaps remained:

1. Multi-word `kind_of(...)` phrases contributed their modifier word roots into `Clause::holds`,
   and general EPC procurement vocabulary lacked a few high-frequency concepts (`authority` /
   `power of attorney`, `host county/region`, `operator/opérateur`, `full time/dedicated`,
   `wheelchair` as `subject`, `service life` synonyms, `equipment/plant`, common SI units, and
   `approved manufacturer` / `aml` / `avl`).
2. Paraphrased tender questions that share little vocabulary with their clause (such as
   `locally` vs `within 50 km` on `t03 Q06` and `spring and early summer` vs `1 March and 31 July`
   on `t03 Q19`) returned `NotFound` under pure lexical rules (`t03`: `22/26` = `84.6%`, exit `1`).
3. Although the parsing worker already runs offline CPU-only layout/table parsing and
   `PP-OCRv6` small ONNX models via RapidOCR `3.10.0` (ADR-0067), `worker/tests/test_docling.py`
   verified only clean synthetic scans and *typed* ruled tables — not skewed, faded French scans
   or scanned ruled tables.

## Considered Options

- **Option A — Expand rules only:** keeps `< 1 ms` matching and zero model calls, but leaves
  paraphrases and hemisphere/calendar equivalences below `90%` on `t03`.
- **Option B — Unconstrained vector retrieval:** risks answering decoys (`ISO 14001` vs
  `ISO 9001`, `performance bond` vs `bid bond`, `approved manufacturer` vs valve overhaul) at
  high cosine similarity.
- **Option C — Stateless rule-first hybrid fallback behind hard refusal gates + degraded-scan
  OCR tests:** run existing lexical rules first; invoke the local `bge-m3-q8_0.gguf` embedder
  only when rules return `None`, filter candidates through every hard refusal gate first, cap
  every fallback match at `Confidence::Low`, and add degraded French scan and scanned ruled-table
  regression tests in CI's `read-pdfs` jobs.

## Decision Outcome

Chosen option: **Option C**.

1. **Rule and vocabulary tightening (`crates/kotev-sectionalizer/src/matching.rs`,
   `crates/kotev-sectionalizer/src/vocabulary.rs`).**
   Exclude every word (`unit.from..unit.to`) of non-personnel multi-word `kind_of(...)` spans from
   `Clause::holds` — preventing modifier and French tail-noun leaks such as `soumission` in
   `garantie de soumission` — while `person_kind(...)` spans (`Concept::keep_head`) exclude
   only modifiers (`unit.from..unit.to.saturating_sub(1)`) so each personnel title keeps its own
   literal role head noun (such as `manager`, `officer`, `engineer`, `superintendent`, `director`)
   without cross-role leakage; every literal root remains in `Clause::literal_roots` for `own_words`
   tie-break checks. Record non-personnel multi-word concepts containing `DOCUMENT_NOUNS` words
   (singular or plural) in `Clause::compound_doc_kinds` so `other_kind` hard-gates mismatched document kinds
   (`hse plan` / `quality plan` vs `hydrotest plan`, `safety policy` vs `privacy policy`) in both
   `best_match` and `semantic_match` with zero embedder calls (`kinds_of` inspects pre-nominal
   modifiers, so French post-nominal document kinds such as `garantie de bonne exécution` remain
   outside `other_kind`).
   Add general EPC procurement terms — `authority` / `power of attorney`,
   `host county/host region/contenu local`, `operator/opérateur`,
   `full time/dedicated/temps plein/dédié`, `wheelchair` as `subject`,
   `lifespan/expected life/designed to last`, `equipment/plant/machinery/apparatus/kit`, SI units
   (`kWh`, `MW`, `kV`, `km`, `MPa`) as hard-gated `Role::Unit` concepts (preserving equivalent
   spellings like `MW` / `megawatt` while blocking `kV` vs `MW`, and omitting ambiguous `mm` so
   uppercase `MM` stays in `asked.exact`), and `approved manufacturer` / `aml` / `avl`
   (`kind_of(&["manufacturer"], ...)`). Do not add `megalitre/ml` or a `"close to"` latch (they
   introduced wrong-clause and halved-phrase regressions during evaluation). No question-specific
   overrides were added, though `"designed to last"` and `"kit"` match `t03 Q03` wording
   (`eval/golden/t03-water-treatment-2027/golden.toml:581`); both are standard UK/EPC terms, and
   `t03` is disclosed as non-held-out.
2. **Stateless gate-protected semantic fallback (`crates/kotev-sectionalizer/src/matching.rs`,
   `crates/kotev-sectionalizer/src/interrogate.rs`, `apps/desktop/src-tauri/src/app.rs`,
   `eval/src/{run,lib,main}.rs`).**
   Export `answer_with_embedder` (`answer` delegates with `None`) and wire
   `App::interrogate_tender` through `TelemetryEmbedder` plus `kotev-eval --embed-url`
   (loopback HTTP and `LLAMA_API_KEY` enforced by `LlamaClient::new`, tracked via
   `CountingEmbedder`). When `best_match` returns `None` and an embedder is present:
   - Return `None` with **zero embedder calls** if `asked.terms` is empty or no live clause passes
     `passes_hard_gates` (`exact`, `required_terms`, `!other_kind`).
   - Embed `[question]` plus eligible clause quotes in sub-batches of at most `8` texts and
     `6,000` bytes (a single quote exceeding `6,000` bytes is sent alone in a 1-text batch rather
     than dropped or looping); validate vector count, consistent nonzero dimension, finiteness, and
     nonzero norm, degrading cleanly to `None` on any error or malformed reply.
   - Accept the top-1 clause only when cosine similarity `>= 0.62`, margin over rank 2 `>= 0.06`,
     and no `look_alike` runner-up sits within `0.10`.
   - Always return `Confidence::Low` so every semantic fallback answer is marked for review.
   - Keep `semantic_match` stateless (no mutable quote-embedding cache) in this change so there is
     zero lock, shred, or C-11 visibility cache-invalidation blast radius.
3. **PaddleOCR + RAGFlow applicability assessment (`worker/kotev_worker/docling_backend.py`,
   `worker/models.json`).**
   - *Already shipped in KotevIQ:* fully offline/CPU-only parsing (`HF_HUB_OFFLINE=1`,
     `TRANSFORMERS_OFFLINE=1`), Apache-2.0 layout/table models (`docling-layout-heron`,
     `tableformer_accurate`), newer `PP-OCRv6_det_small.onnx` + `PP-OCRv6_rec_small.onnx` +
     `ch_ppocr_mobile_v2.0_cls_mobile.onnx` via RapidOCR `3.10.0` (`onnxruntime`), automatic
     scan detection (`STAMP_CHARS = 200`, `SCAN_COVER = 0.5`) routing to `OcrMode.FULL_PAGE`,
     `replace_broken_text_layer=True`, `lang=["iso:fr"]` covering French and English, Markdown
     table export, and line-end hyphen joining in `crates/kotev-sectionalizer/src/text.rs`.
   - *Intentionally rejected:* RAGFlow (server/network RAG stack conflicts with local-first
     desktop storage), PaddlePaddle runtime (RapidOCR ONNX avoids that dependency),
     `PaddleOCR-VL` 0.9B VLM (excess weight for 8/16 GiB CPU-only laptops), MCP OCR server (worker
     uses bounded stdio JSON-RPC 2.0 with no network port), and Turkish `PP-OCRv5` (KotevIQ targets
     EN/FR).
   - *Lesson adopted:* "supported" does not mean measured well on target-language degraded scans.
     Added deterministic `degraded_scan(pdf, *, angle=1.5)` in `worker/tests/pdf_samples.py` and
     two OCR regression tests in `worker/tests/test_docling.py`, exercised by CI's `read-pdfs`
     jobs on Ubuntu and Windows.

## Measured Results (2027-01-01)

- **Zero-model `own_words` (`crates/kotev-sectionalizer/tests/own_words.rs`):** `41/53 -> 44/53`
  (`substation` `22/26 -> 23/26`, `hospital` `19/27 -> 21/27`), `26/26` decoys refused, `0`
  confident wrong `"met"`.
- **Zero-model `kotev-eval --set full` (release, deterministic):** `76/81 (93.8%) -> 77/81 (95.1%)`
  (`t01` `27/27`, `t02` `28/28`, `t03` `21/26 -> 22/26 = 84.6%`, `0` wrong-clause answers),
  `108/108 (100.0%)` mandatory recall, `23/23 (100.0%)` decoys, `0` CWM,
  `answers_95ci=[88.0%, 98.1%]`, `macro_f1=68.1%`, `brier=0.4077`, `ece=0.6006` (exit `1`).
- **Live `bge-m3-q8_0.gguf` `kotev-eval --set full --embed-url` (5 repeats, `127.0.0.1:18090`,
  Intel Core i7-1355U, CPU-only, host load ~13–18 / 44% scaling):** identical across all 5 runs:
  `t01` `27/27 (100.0%)`, `t02` `28/28 (100.0%)`, `t03` **`24/26 (92.3%)`** (`Q06` and `Q19`
  resolved at `Confidence::Low`; `Q07` and `Q10` safely `NotFound`), overall **`79/81 (97.5%)`**
  (`answers_95ci=[91.4%, 99.3%]`), `108/108 (100.0%)` mandatory recall, `23/23 (100.0%)` decoys,
  `0` CWM, `macro_f1=68.1%`, `brier=0.4151`, `ece=0.6253`, **`PASS` (exit `0`)**.
  `calls=60 texts=460 ok=60 errors=0` every run; embedder `total_ms` median **`103,628 ms`**
  (range `70,908–189,201 ms`), `run_ms` median **`103,932 ms`** (range `71,204–189,629 ms`).
- **Live `bge-m3-q8_0.gguf` 60-decoy check (`t01`/`t02` decoys from `eval/tests/decoys.rs`):**
  Before adding `approved manufacturer`, `D27` (*"Must the pressure safety valves come from an
  approved manufacturer?"*) matched `t02 R15` valve overhaul (`cos = 0.6485`) at `Confidence::Low`
  (`56/60`). After adding `approved manufacturer` / `aml` / `avl` (`kind_of(&["manufacturer"], ...)`),
  the live check reported **`57/60`** (`t01` `29/30` only existing `D30`; `t02` `28/30` only
  existing `D19` and `D26`), **`0` new decoy leaks**, `0` CWM, `calls=187 texts=1453 ok=187
  errors=0 total_ms=222958 run_ms=223370`.

## Consequences

- Good, because all three synthetic golden tenders pass `>= 90%` (`79/81 = 97.5%`, lower 95%
  Wilson bound `91.4%`) with a real local MIT embedding model, `0` CWM, `0` new decoy leaks, and
  every semantic fallback match forced to `Confidence::Low` for human review.
- Neutral, because keeping `semantic_match` stateless makes uncached fallback calls slow on CPU
  (median `103.6 s`, range `70.9–189.2 s` — 2.67× spread under heavy shared host load, so
  timings are indicative/inconclusive pending idle `G-19` runs; `54/81` rule hits short-circuit
  with `0` embedder calls, while the 23 decoys and 4 `t03` misses enter `semantic_match` and make
  `0` calls only when hard gates eliminate every live clause). Per-tender clause-vector caching is
  deferred until idle reference-laptop timings are collected under `G-19`. Local worker runs skip
  the two new Docling OCR tests without models; they execute in CI's `read-pdfs` jobs on Ubuntu
  and Windows.
- Bad, because `G-05` remains open (zero-model `t03` is `84.6%`, external World Bank EN/FR
  `27/32 = 84.4%` was not re-run with `bge-m3`, and real unseen client tenders have not run), and
  `G-06` remains open. Look-alike OCR characters (`0/O`, `1/I`) remain a human-review requirement
  on scanned tables and part codes (C-03).

## Confirmation

- `fr_97_hybrid_fallback_resolves_paraphrase_at_low_confidence`
- `t_wrong_met_hybrid_hard_gates_block_cosine_one_decoys_without_calling_embedder`
- `uc_14_hybrid_refuses_close_margin_and_look_alike_rivals`
- `uc_14_hybrid_degrades_to_not_found_on_error_or_malformed_vectors`
- `uc_14_hybrid_batches_multiple_requests_handles_oversized_quote_and_rejects_dim_drift`
- `fr_97_personnel_kind_concepts_answer_generic_role_questions`
- `t_wrong_met_compound_kind_excludes_document_heads_and_french_tail_nouns`
- `t_wrong_met_si_units_are_hard_gated_across_rules_and_hybrid_while_preserving_synonyms`
- `c_11_hybrid_embedder_never_receives_other_departments_clauses`
- `fr_71_cli_refuses_non_loopback_or_unkeyed_embed_url`
- `test_fr_80_a_skewed_faded_french_scan_preserves_accents_and_clauses`
- `test_fr_80_a_scanned_ruled_table_keeps_its_rows_and_figures`
