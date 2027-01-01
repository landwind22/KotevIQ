---
status: accepted
date: 2027-01-01
decision-makers: AI agent, for the repository owner to review
---

# Cache clause embeddings safely per tender and unify French post-nominal document-kind gating

## Context and Problem Statement

[ADR-0100](ADR-0100-gated-hybrid-question-matching-and-degraded-scan-ocr-verification.md)
introduced the stateless, gate-protected `bge-m3-q8_0.gguf` semantic fallback behind hard refusal
rules (`79/81 = 97.5%`, `t03 = 24/26 = 92.3%`, `0` CWM, `0` new decoy leaks), and deliberately
deferred clause-vector caching until its blast radius across `C-11` department visibility, `C-08`
shredding, passcode lock sealing, and embedding-model restarts was designed cleanly. Three gaps
remained:

1. **Repeated CPU encoder prefill on identical clause quotes.** Every uncached fallback call
   re-embedded eligible tender clause quotes across questions (`60` HTTP calls and `460` texts on
   `kotev-eval --set full`, `187` calls and `1,453` texts on the 60-decoy suite).
2. **Pre-nominal-only document-kind gating.** `kinds_of` in `matching.rs` inspected pre-nominal
   modifiers only, leaving French post-nominal document kinds (such as `garantie de bonne
   exécution` vs `garantie de soumission`) outside the hard `other_kind` gate across both lexical
   rules and the semantic fallback.
3. **UK/US `licence`/`license` root split.** `IRREGULAR` in `roots.rs` mapped `"licence"` to
   `"license"`, which did not unify `"licences"`, `"licenses"`, `"licensed"`, and `"licensing"`
   into one root.

## Considered Options

- **Option A — Keep `semantic_match` stateless:** zero cache-invalidation surface, but repeats
  identical clause-quote encoding on every fallback query (`~145 s` median under shared host load).
- **Option B — Unbounded global quote-text cache:** leaks cached embeddings across workpacks,
  departments (`C-11`), shredded tenders (`C-08`), passcode locks, and swapped models.
- **Option C — Bounded, visibility-scoped `ClauseVectorCache` + `InterrogationCache` with epoch
  guard + unified `doc_kinds` + `("licence", "licens")`:** reuse clause vectors strictly within
  one workpack and visible `ReqId` set, purge on shred/lock/mode-A reattach, refuse dimension drift
  without poisoning existing entries, unify pre-nominal and French post-nominal document-kind
  extraction, and unify UK/US `licence`/`license` inflections.

## Decision Outcome

Chosen option: **Option C**.

1. **Bounded `ClauseVectorCache` (`crates/kotev-sectionalizer/src/matching.rs`,
   `crates/kotev-sectionalizer/src/interrogate.rs`, `crates/kotev-sectionalizer/src/lib.rs`).**
   - Stores at most `MAX_CACHED_CLAUSES = 2_048` entries keyed strictly by `(ReqId, exact quote)`
     mapping to `Arc<[f32]>` (invalidates automatically when a clause's text changes).
   - Rejects non-finite or zero-norm vectors, refuses cross-dimension mixing (`dim` drift) without
     poisoning cached entries when a cache hit is already in use, and clears before inserting if a
     full miss batch returns a new model dimension.
   - Provides `subset(&BTreeSet<ReqId>)` and `merge_from(&Self)` so callers isolate department
     visibility (`C-11`) before running `answer_with_embedder_cached`.
2. **Bounded `InterrogationCache` and lifecycle purging (`apps/desktop/src-tauri/src/app.rs`).**
   - Caps cached tenders at `MAX_CACHED_WORKPACKS = 16` with LRU eviction via monotonic
     `clock_seq`.
   - Protects concurrent in-flight queries with an `epoch` counter: `merge_if_current` drops any
     late write whose `expected_epoch` predates a `clear_all()` or `remove(workpack_id)` call.
   - Purges via `clear_all()` (`clear_interrogation_cache`) on `attach_mode_a_with_pids`,
     `app_lock_status`, `check_unlocked`, `ensure_unlocked`, `configure_app_lock`, `lock_app_now`
     (when locked), and `destroy_local_data_view`, and via `remove(workpack_id)` inside
     `clear_shredded`.
   - Refuses queries against shredded tenders at the top of `interrogate_tender` (`leave_shredded`
     + `NotFound`) before touching the cache or calling the embedder (`C-08`).
3. **Unified `doc_kinds` with French post-nominal window (`crates/kotev-sectionalizer/src/matching.rs`).**
   - Replaces separate `kinds_of` / `compound_doc_kinds` paths with `doc_kinds(text, units,
     include_compound)` supporting a bounded `FRENCH_GENITIVE` (`de`/`du`/`des`/`d'` with apostrophe
     elision guard so English `"Form D"` never matches) post-nominal window so French document
     kinds hard-gate mismatched clauses consistently in both lexical rules and semantic fallback.
4. **UK/US `licence` root unification (`crates/kotev-sectionalizer/src/roots.rs`).**
   - Maps `"licence"` to `"licens"` in `IRREGULAR`, unifying `licence`, `licences`, `license`,
     `licenses`, `licensed`, and `licensing`.
5. **CLI A/B flag (`eval/src/{run,lib,main}.rs`).**
   - Exports `run_tender_with_options` and `evaluate_with_options` and adds `--no-embed-cache`
     (default cache on), reporting `cache=on|off` in the summary telemetry line.

## Measured Results (`benchmark-checklist`, 2027-01-01)

- **Claim tested:** Enabling `ClauseVectorCache` across questions of one tender cuts repeated
  `bge-m3-q8_0.gguf` embedding work and end-to-end `kotev-eval --set full --embed-url` latency
  with zero accuracy or safety change.
- **Environment & tuning parity (Q2):** Release `./target/release/kotev-eval` against
  `llama-server b13501` (`bge-m3-q8_0.gguf`, `634,553,760` bytes) on Intel Core i7-1355U (`nproc =
  12`, CPU-only), exact shipped args (`crates/kotev-ai/src/llama.rs`): `--host 127.0.0.1 --port
  18091 --no-webui -np 1 -c 2048 -fa on -t 6 -tb 10 --embeddings --ubatch-size 2048 --batch-size
  2048` with random 32-byte hex `LLAMA_API_KEY` env var (`/health` HTTP `200`, unauthenticated
  `/v1/models` HTTP `401`). Both sides used the exact same binary, server, flags, and golden set;
  only `--no-embed-cache` differed.
- **Host noise disclosure:** Shared host ran unrelated background workloads (5 Python workers and
  2 Java processes) pushing load average from `5.32` at start to `9.40–22.56` during the 5 pairs,
  and paging `llama-server` `VmRSS` from `773.3 MiB` (`791,888 KiB`) down to `374.7–413.7 MiB`
  (`383,664–423,620 KiB`) during pairs 3–5.
  Sides were strictly alternated (`A1, B1, ..., A5, B5`) so both sides experienced the same drift.
  Raw stdout lines (`calls`/`texts`/`total_ms`/`run_ms`/`load`/`VmRSS`) were captured in the
  session run log; JSON report artifacts (`report_a1..b5.json`, `decoy_on.json`) store scores,
  CIs, calibration, and F1.
- **Alternating 5-pair results (Q4, Q5, Q6, Q7 — every run `rc=0`, `errors=0`, `79/81 = 97.5%`,
  `t01 27/27`, `t02 28/28`, `t03 24/26 = 92.3%`, `108/108` recall, `23/23` decoys, `0` CWM,
  `answers_95ci=[91.4%, 99.3%]`, `macro_f1=68.1%`, `brier=0.4151`, `ece=0.6253`):**

| Pair | Side A (`cache=off`) `total_ms` / `run_ms` | Side B (`cache=on`) `total_ms` / `run_ms` | Pair Speedup (`total_ms`) | Load (`A` / `B`) | `VmRSS` (`A` / `B`, KiB) |
|---|---|---|---|---|---|
| 1 | `145,185` / `145,541` | `40,971` / `41,300` | `3.54x` | `9.40` / `9.78` | `789,108` / `790,044` |
| 2 | `153,619` / `153,997` | `55,297` / `55,749` | `2.78x` | `11.66` / `12.94` | `790,980` / `791,888` |
| 3 | `482,157` / `482,923` | `171,995` / `172,724` | `2.80x` | `21.48` / `22.56` | `383,664` / `419,752` |
| 4 | `126,633` / `127,080` | `33,129` / `33,423` | `3.82x` | `11.01` / `9.96` | `420,724` / `421,676` |
| 5 | `132,731` / `133,101` | `36,981` / `37,307` | `3.59x` | `12.02` / `11.97` | `422,636` / `423,620` |
| **Median (range)** | **`145,185`** (`126,633–482,157`) / `145,541` | **`40,971`** (`33,129–171,995`) / `41,300` | **`3.54x` median** (`2.78x–3.82x` all pairs) | — | — |

- **Work counts & physical-limit arithmetic (Q1, Q3, Q7):**
  - `cache=off`: `calls=60 texts=460 ok=60 errors=0` every run.
  - `cache=on`: `calls=25 texts=147 ok=25 errors=0` every run (**`-58.3%` HTTP calls**, **`-68.0%` texts embedded**).
  - Pure text-count ratio is `460 / 147 = 3.13x`. Pairs 2 (`2.78x`) and 3 (`2.80x`) sit below
    `3.13x`, while pairs 1 (`3.54x`), 4 (`3.82x`), and 5 (`3.59x`) exceed it; the `3.54x` median
    exceeding `3.13x` is **inferred** (tokens and bytes are not logged by `CountingEmbedder`) to
    reflect eliminating repeated longer clause quotes and 35 loopback HTTP round-trips.
  - Limiter (**inferred** from text counts and the 2026-12-19 `bge-m3` CPU profile, no separate
    profiler trace taken during this A/B): CPU encoder prefill inside `llama-server`. Pair 3 spike
    and overall range overlap between `B3 = 171,995 ms` and `A4/A5 = 126,633–132,731 ms` reflect
    external host load `21.5–22.6` and RSS paging.
- **Verdict:** **Faster** on matched alternating pairs (`5/5` pairs faster `2.78x–3.82x`,
  deterministic `-68.0%` texts and `-58.3%` calls); **absolute idle-laptop latency remains
  inconclusive** pending idle `G-19` runs.
- **60-decoy cached verification (single run, not a timing A/B, load `17.90–22.34`):**
  `57/60` (`0` new leaks, `0` errors; exact existing Low-confidence neighbours `t01: D30`,
  `t02: D19, D26`), `calls=41 texts=125 ok=41 errors=0` vs ADR-0100 uncached baseline
  `calls=187 texts=1453` (**`-78.1%` calls**, **`-91.4%` texts**), `total_ms=142,142 ms`
  (`run_ms=143,158 ms`, `VmRSS=769.5 MiB` / `787,936 KiB`).
- **Zero-model baseline unchanged:** `kotev-eval --set full` returns `77/81 (95.1%)`,
  `t03 22/26 (84.6%)`, `108/108` recall, `23/23` decoys, `0` CWM, exit `1`.

## Consequences

- Good, because repeated tender interrogation drops `68.0%` of embedded texts on `kotev-eval`
  (`91.4%` on the 60-decoy workload) and runs `2.78x–3.82x` faster in every matched pair without
  altering scores, decoys, `C-11` isolation, `C-08` shredding, or passcode-lock guarantees.
- Good, because French post-nominal document kinds and UK/US `licence`/`license` spellings are
  now gated and matched symmetrically across both lexical rules and the semantic fallback.
- Neutral, because `G-05` and `G-06` remain open (zero-model `t03` is `84.6%`, external World Bank
  EN/FR remains unmeasured with `bge-m3`, and real client tenders have not run), and absolute
  idle-laptop latency awaits `G-19`.

## Confirmation

- `fr_97_hybrid_cache_reuses_clause_vectors_invalidates_on_quote_change_and_rejects_dim_drift`
- `t_wrong_met_french_post_nominal_doc_kinds_are_hard_gated_across_rules_and_hybrid`
- `fr_97_uk_and_us_licence_spellings_match_and_gate_symmetrically`
- `c_08_interrogation_cache_evicts_lru_drops_stale_epoch_and_removes_shredded_workpack`
- `c_11_and_c_08_interrogation_cache_reuses_vectors_isolates_departments_and_purges_on_shred_and_lock`
- `cli_parses_no_embed_cache_flag_without_consuming_next_flag`
