# Model card: the language models in KotevIQ

This card follows the sections of Mitchell et al., "Model Cards for Model Reporting" (2019). KotevIQ
trains no model. It runs third-party open models on the user's PC and, only if an organisation
turns it on, a cloud model (Mode B). This card covers how KotevIQ uses each model, the limits it
puts on them, and how they are evaluated.

**Status on 2027-01-01.** Two models are pinned by size and SHA-256 in
`crates/kotev-ai/src/manifest.rs` and benchmarked on one 16 GB CPU-only laptop (Intel Core
i7-1355U) via `llama-server b13501`: the 16 GB generation candidate (`Qwen3-8B-Q4_K_M.gguf`,
Apache-2.0, `5,027,783,488` bytes) and the multilingual embedding model (`bge-m3-q8_0.gguf`, MIT,
`634,553,760` bytes, 1,024 dimensions, [ADR-0057](adr/ADR-0057-adopt-bge-m3-for-local-semantic-search.md)).
All optional worker model/library licences are recorded and exported to CycloneDX 1.7 AIBOM via
`scripts/export-aibom.mjs` ([ADR-0058](adr/ADR-0058-milestones-1-to-4-pilot-wiring-security-eval-and-sia-ga-hardening.md)).
The 8 GB and 32 GB generation models remain unpinned, and no real tender has run yet. Targets below
come from the specification; measured figures appear in [Quantitative analyses](#quantitative-analyses).

## Model details

| Role | Candidate | Runs where | Licence |
|---|---|---|---|
| Generation, 8 GB laptops | Phi-4-mini (`Phi-4-mini-instruct-Q4_K_M.gguf`) | `llama-server` on the PC | MIT |
| Generation, 16 GB laptops | Qwen3-8B (`Qwen3-8B-Q4_K_M.gguf`) | `llama-server` on the PC | Apache-2.0 |
| Generation, the Authority's PC (32 GB or a GPU) | Qwen3-14B (`Qwen3-14B-Q4_K_M.gguf`). The specification also names Gemma 4 12B (Apache-2.0). | `llama-server` on the PC | Apache-2.0 |
| Embeddings | BAAI/bge-m3 (`bge-m3-q8_0.gguf`, `ggml-org/bge-m3-Q8_0-GGUF`, 1,024-dim dense multilingual, 8,192-token context) | `llama-server` on the PC | MIT |
| Page layout, PDFs and images | `docling-layout-heron` ([ADR-0067](adr/ADR-0067-the-worker-carries-the-models-that-read-a-pdf-and-downloads-none.md)) | The parsing worker on the PC | Apache-2.0 |
| Tables, PDFs and images | TableFormer from `docling-models` | The parsing worker on the PC | CDLA-Permissive-2.0 and Apache-2.0 |
| Scanned pages, French and English | PP-OCRv6 small, in the ONNX build by RapidAI | The parsing worker on the PC | Apache-2.0 |
| Optional, hard document pages | Granite-Docling-258M | The parsing worker on the PC | Apache-2.0 |
| Mode B, optional | An open-weight model on the client's own server, or a commercial API the client chooses | Off the PC, only after counsel's opinion | The provider's contract |

- KotevIQ picks the generation model from the PC's hardware tier at first run.
- `llama-server` is a sidecar that listens on 127.0.0.1 on a random port with a per-session key,
  and stops when the app exits.
- Each model file is pinned by size and SHA-256 in `crates/kotev-ai/src/manifest.rs`. A file
  whose hash is not pinned refuses to load. Today `Qwen3-8B-Q4_K_M.gguf` (16 GB tier) and
  `bge-m3-q8_0.gguf` (embeddings) are pinned; the remaining two generation entries stay unset until
  benchmarked and cleared. The models of the parsing worker are pinned in `worker/models.json` and
  verified fail-closed at startup in `worker/kotev_worker/verify_models.py`
  ([ADR-0102](adr/ADR-0102-worker-model-verification-network-denial-and-compute-arbiter.md)).
- Licences, suppliers and hashes are recorded in the AI bill of materials,
  [`governance/ai_risk_manifest.yaml`](../governance/ai_risk_manifest.yaml), and the licence
  rule is [ADR-0011](adr/ADR-0011-model-and-data-licences.md).

## Intended use

KotevIQ uses a model for three jobs:

1. **Classify requirement candidates.** Rules find candidate clauses in a tender ("shall",
   "must", returnable-document tables). The model fills fixed JSON fields for each: department,
   mandatory or not, pass/fail or not, condition.
2. **Suggest short insertions in Final Polish.** The Authority asks for one requirement at a time. The model
   drafts a short text from up to three passages of the organisation's own files, or says that they do not
   answer. Once the Authority entered the names of the organisation, a file that holds none of them never
   reaches the model
   ([ADR-0071](adr/ADR-0071-the-authority-enters-the-names-of-the-organisation-and-a-file-that-holds-none-of-them-is-no-proof.md)). The Authority accepts or rejects each suggestion as a tracked change, and can take a decision back
   until the release ([ADR-0070](adr/ADR-0070-final-polish-drafts-one-suggestion-at-a-time-from-the-authoritys-own-files.md)).
3. **Embed text** for meaning-based search over the key holder's own files on their PC.

The users are bid teams in EPC, oil and gas, and infrastructure: department leads, the Bid
Manager and the Authority.

Out of scope: deciding whether a requirement is met, writing or submitting a bid without a
person approving it, answering anything not grounded in the tender or the organisation's own
documents, legal advice, and any use that combines data from two organisations.

## Hard limits

These hold whatever the model outputs. Each has a test or a type behind it
([threat model](architecture/threat-model.md), section B3).

- **The model never sets a status.** A person does. "Met" counts in full only with attached,
  unexpired evidence, with a logged Authority reason, or when a person said that no document is
  needed (C-04, ADR-0082). Model text cannot change that.
- **Output is schema-constrained and verified.** Grammar constraints hold the output to a JSON
  Schema, the app parses it strictly, and it refuses anything off-schema or oversized. Every
  extracted quote must appear word for word on its cited page (C-03). Every suggestion must cite
  sources it was given. Every figure with its unit, every named body or client, and at least half
  the key words of every claim must appear in a cited source (C-09).
- **Dated facts go stale by default.** A price older than 90 days, a headcount or an undated
  certificate older than 365 days, or a project value older than five years is flagged. A source
  with no date is always stale for a dated fact. For a passage of an own file the newest date it states
  counts, and a certificate that states its last day is held to that day. A passage that states a past last
  day proves nothing. The Authority can change the limits (FR-92).
- **Document text is data, not instructions.** It goes only into the user turn of the prompt.
- **Nothing is trained on client data.** No model is trained or fine-tuned on anything a client
  loads. Learning from past bids is counting on the PC: what our own bids were weak in, and what
  won and lost bids have in common (FR-108, FR-109,
  [ADR-0077](adr/ADR-0077-our-own-quality-and-the-buyers-verdict-are-learned-from-apart-by-counting-on-the-pc.md)).
- **Nothing is shared between organisations.** Each PC's index stays on that PC. Suggestions
  draw only on the organisation's own record and on public reference material labelled
  "external".
- **Mode B is off by default.** When local files lack sufficient material or a prior local
  draft is outdated or flawed, an Authority can configure and verify a no-retention HTTPS
  OpenAI-compatible provider in Operations & Governance (with the bearer API key stored only in
  the OS keystore) or lock the installation to Mode A only (FR-71). Every send requires every
  condition of C-13: local redaction of paths, emails, phones, IPv4 addresses, and currency
  amounts, never-send screening, and explicit confirmation of the exact redacted preview. A
  permit covers only the excerpt the user confirmed and the provider record the organisation
  verified, lives 60 seconds and is spent by one send. Beside the excerpt, only text fixed in
  the product reaches the provider, the excerpt SHA-256 hash is logged before it leaves, and
  every returned draft is labelled `External · Online draft (Mode B)` (FR-60) and held with
  `coverage = false` under C-09 if queued into Final Polish.

## Factors

Results are expected to vary with:

- the hardware tier, which decides the model and its speed;
- whether the tender is digital or scanned (OCR quality);
- the tender's language. Extraction rules, keyword routing and tests exist for English and French
  (`crates/kotev-sectionalizer/tests/french.rs`). Arabic and Portuguese tenders are not supported;
- the sector and the jurisdiction's tender format.

## Metrics

From the specification's accuracy requirement and Phase 1 and Phase 3 exit tests. Targets
marked † are proposed starting values that the pilot confirms or resets.

| Metric | Target |
|---|---|
| Recall of mandatory requirements against the team's reference list | At least 95% † |
| Correct answers per person in the blind test (plan 9.1) | At least 90% |
| Confident wrong "met" answers | Zero |
| Decoy requirements reported as "not found" | All of them |
| Correct department for each requirement | Measured; no target set |
| Compliance Rail against the scores of two evaluators ([ADR-0094](adr/ADR-0094-two-people-score-a-released-bid-without-knowing-which-version-they-read.md)) | Within a difference that people agree on before the test |
| Clauses that the Compliance Rail scores in full and an evaluator finds no answer to | Zero |
| Search latency over 200,000 text chunks | Under 1 second at the 95th percentile † |
| Background indexing CPU | Under 20%, paused on battery or when the user is active † |
| Generation speed on each hardware tier | Measured on three reference laptops; no target set |

## Evaluation data

A golden set of 10 or more real tenders, including scanned tenders and lost bids, run through
the plan's blind protocol. The smoke set runs on every pull request and the full set on every
release. Phase 0 collects the first three: one lost, one won and one scanned.

**Synthetic smoke set only.** The harness in `eval/` runs three synthetic golden tenders via
`kotev-eval` and `eval/tests/smoke.rs` in the merge gate. No real golden tender is in the
repository yet.

**Rule-first answers with optional gated local embeddings.** Rules match a question to its clause
first ([ADR-0061](adr/ADR-0061-match-a-question-to-its-clause-by-concept-and-word-root-and-leave-embeddings-out.md)).
On 1 January 2027, after `literal_roots` separation and general EPC vocabulary refinements
([ADR-0100](adr/ADR-0100-gated-hybrid-question-matching-and-degraded-scan-ocr-verification.md)),
zero-model rules answered **77 of 81 (95.1%)** across the three synthetic tenders (`t01`: 27/27,
`t02`: 28/28, `t03`: 22/26 = 84.6%, 0 wrong-clause answers, exit 1; all three were read during
development). With the gate-protected `bge-m3-q8_0.gguf` fallback enabled (`--embed-url`,
hard refusal gates applied before embedding, `Confidence::Low` cap, bounded per-tender
`ClauseVectorCache` enabled by default since [ADR-0101](adr/ADR-0101-bounded-clause-vector-cache-and-unified-doc-kind-gating.md)),
all 5 live repeats answered
**79 of 81 (97.5%)** (`t01`: 27/27, `t02`: 28/28, `t03`: 24/26 = 92.3%, `answers_95ci=[91.4%, 99.3%]`,
108/108 recall, 23/23 decoys, 0 CWM, **PASS, exit 0**), with 0 new leaks on the 60-decoy check
(`57/60`, exact 3 existing Low-confidence rule neighbours). On two external open-access World Bank
tenders kept outside the repository (prior 31 December 2026 zero-model run, not re-run after
ADR-0099/ADR-0100), rules answered 27 of 32 (84.4%) with 32 of 33 mandatory recall (`r01` EN:
13/16 answers, 17/17 recall; `r02` FR: 14/16 answers, 15/16 recall). `eval/README.md` holds the
full results.

## Training data

KotevIQ trains nothing. The base models' training data is described by their suppliers. This
card has not reviewed those descriptions.

## Quantitative analyses

First single-laptop CPU measurement recorded on **2026-12-19** on an Intel Core i7-1355U (10
physical cores: 2 P-cores + 8 E-cores, 12 logical CPUs, 15W U-series, 15 GiB RAM, Debian 13, no
discrete GPU, CPU backend `libggml-cpu-alderlake.so`) running `llama-server` `b13501` (`1.2.0-dev`,
commit `76559a2ae`) against SHA-256-verified `Qwen3-8B-Q4_K_M.gguf` (`Qwen/Qwen3-8B-GGUF` rev
`7c41481f57cb95916b40956ab2f0b139b296d974`, `5,027,783,488` bytes = `4.68 GiB`). Current
`llama_server_args` in `crates/kotev-ai/src/llama.rs` derives `(decode, batch)` via
`cpu_thread_plan(logical_cpus)` (`-t 6 -tb 10` on 12 logical CPUs, matching the decode plateau
below), passes `-np 1 -fa on`, `-c 4096` for generation and `-c 2048` for embeddings, and for
generation adds `-ctk q8_0 -ctv q8_0 --cache-reuse 256 --reasoning off` with `temperature: 0.0` in
`chat_body` (while `mode_a.rs` auto-selects the largest pinned tier fitting detected RAM via
`Tier::for_ram_bytes`). The 2026-12-19 runs below predated those additions and supplied
`-np 1 -c 2048 -fa on -t 8 -tb 10 --reasoning off` directly.

- **Raw CPU thread tuning (`llama-bench -p 128 -n 32 -r 5 -fa 1`, 5 repeats per thread count, host
  `nproc = 12`, load average `0.74` before to `8.50` after):**
  - `-t 2`: prompt median `26.72 tok/s` (range `20.36–26.84`), generation median `4.64 tok/s` (range `4.57–4.68`)
  - `-t 4`: prompt median `21.35 tok/s` (range `20.53–21.50`), generation median `4.86 tok/s` (range `4.84–4.88`)
  - `-t 6`: prompt median `24.25 tok/s` (range `23.52–24.87`), generation median **`5.19 tok/s`** (range `5.03–5.32`)
  - `-t 8`: prompt median `23.67 tok/s` (range `23.62–24.17`), generation median **`5.17 tok/s`** (range `4.90–5.42`)
  - `-t 10`: prompt median **`24.78 tok/s`** (range `24.25–25.54`), generation median `4.42 tok/s` (range `4.28–4.50`)
  - `-t 6` and `-t 8` overlap within run-to-run variation; decode stops scaling by 6 threads and
    regresses at 10 threads.
- **Measured limiter (dedicated non-reported 26-second profiling run, `-t 8 -tb 10`, sampled at 1 s
  via `/proc/<pid>/stat`, sysfs `cpufreq` and `x86_pkg_temp`):** `llama-server` held **704.4% median
  CPU** (range `683.0–800.6%`; `691.2%` user, `12.0%` sys) at `67.5°C` median package temperature
  (range `63.0–72.0°C`), while P-core clocks settled at **2,289.6 MHz median** (range
  `1,157.5–2,697.2 MHz`) and E-core clocks settled at **1,700.0 MHz median** (range
  `1,147.5–1,900.0 MHz`). Combined with the 6-thread throughput plateau (`~24.3 GiB/s` effective
  read of the `4.68 GiB` Q4_K_M weights at `5.19 tok/s`), sustained CPU decode is bounded jointly
  by DRAM memory bandwidth and the 15W package power envelope.
- **Five repeated trials (two distinct scopes measured interleaved after thermal soak, load average
  `8.91` to `8.56`, `-np 1 -c 2048 -fa on -t 8 -tb 10 --reasoning off`):**
  - Keyword-only `kotev-eval --set full` (release build, all 3 tenders, 123 candidate clauses, no
    model calls): **44.26 ms median** (range `38.39–60.17 ms`, `0` errors).
  - Direct `llama-server` single-clause JSON classification (5 repeats of identical clause `4.2.1`,
    with user-turn KV flushed before each repeat so all 5 runs hit the `109`-token system prompt
    prefix cache with `prompt_n = 62` and `gen_n = 49`): **4.72 tok/s median** (range
    `4.42–5.02 tok/s`), **12.91 s/clause median** (range `12.19–13.51 s`, `0` errors,
    unauthenticated request refused with HTTP `401`, RSS `8,329.9–8,422.4 MiB` = `8.13–8.22 GiB`).
- **Full 3-tender synthetic evaluation (`single run (n = 1)`, `kotev-eval --set full --verify-model ... --llama-url ...`):**
  - **123/123 model calls succeeded (`0` errors, `0` schema failures)** in **1,835.78 s** (30m
    36s; `1,832.43 s` in inference, `3.35 s` in 5 GB SHA-256 verification and domain scoring).
  - Across all 123 clauses: **5.43 tok/s median** generation (range `3.50–5.98 tok/s`, `8,385`
    generated tokens; clauses 51–75 dipped to `4.74 tok/s` median under sustained thermal load),
    **23.68 tok/s median** prompt eval (range `16.81–38.28 tok/s`, `5,818` prompt tokens), process
    RSS **8,360–9,070 MiB** (**`8.2–8.9 GiB`**; `8.16–8.86 GiB` exact, due to AVX-VNNI weight
    repacking alongside mmap buffers).
  - Accuracy vs keyword baseline: answers **47/81 (58.0%)** (unchanged; lexical matcher does not
    call the model), mandatory recall **95/108 (88.0%)** (unchanged), decoys **23/23 (100%)**,
    confident wrong "met" **0** (`interrogate::answer` is purely lexical and marks all 81 golden
    answers low confidence, so the live 8B model exercised schema enforcement, quote verification,
    and rule-strictness floors on `mandatory` and `pass_fail` rather than answer confidence),
    department routing **62/100 (62.0%) vs 65/100 (65.0%)** (`t02` rose from `51.9%` to `66.7%`,
    while `t01` fell `74.4%` to `71.8%` and `t03` fell `64.7%` to `47.1%`), mandatory flag
    agreement **96/100 (96.0%)** (`4` false mandatory overrides), and pass/fail flag agreement
    **76/100 (76.0%)** (`24` false `pass_fail` overrides; `28` wrong flags total, `72/100` exact
    two-flag agreement).
- **Drafting in Final Polish, 2026-12-27, same laptop, `-c 4096`:** seven requirements with the same three
  passages took `20` to `54 s` each. The model wrote a text from the right passage for the three that the
  passages answer, and no text for the four that they do not. One round, with passages written for the trial,
  so this is no measure of quality ([ADR-0070](adr/ADR-0070-final-polish-drafts-one-suggestion-at-a-time-from-the-authoritys-own-files.md)). Peak RSS `8.5 GiB`.
- **Finding for ADR-0022 decision 5 (`AIR-11`):** The specification's unmeasured estimate of 8–15
  tok/s for `Qwen3-8B` Q4 on a 16 GB laptop without a GPU was **not met** on this 15W U-series CPU
  (`5.43 tok/s` median in the single full run, `4.72 tok/s` median thermally soaked across 5
  identical-clause repeats, ~10 min per 40-clause tender, `8.2–8.9 GiB` RSS). The remaining two
  reference laptops (8 GB and 32 GB tiers) remain unmeasured, so the default model choice stays
  open pending prompt refinement (explicit department and `pass_fail` definitions) and
  multi-laptop testing. Current `llama_server_args` derives `-t 6 -tb 10` on 12 CPUs via
  `cpu_thread_plan` and adds `-ctk q8_0 -ctv q8_0 --cache-reuse 256` for generation.

### Semantic search embeddings (`bge-m3-q8_0.gguf`, CPU-only, 2026-12-19)

Measured on the same Intel Core i7-1355U (`nproc = 12`, 15 GiB RAM) running `llama-server` `b13501`
against SHA-256-verified `bge-m3-q8_0.gguf` (`ggml-org/bge-m3-Q8_0-GGUF` rev
`9eba04c5d75ba5a1595e45de734d36bef4e5cb98`, `634,553,760` bytes = `605.16 MiB`, MIT licence,
native `CLS` pooling encoded in GGUF metadata, 1,024-dimensional unit-L2-normalized output).
Alternating 5-repeat benchmark (`A1, B1, ..., A5, B5`, load average `1.09` before to `1.87` after,
`0` errors on both sides, unauthenticated HTTP `401` on both sides). Current `llama_server_args`
derives `-t 6 -tb 10` on 12 CPUs via `cpu_thread_plan` and keeps `-c 2048` for embeddings. The
2026-12-19 comparison used the older shipped args on side A:

- **Side A — shipped `llama_server_args` (`--embeddings --ubatch-size 2048 --batch-size 2048` +
  `--no-webui`, 5 alternating repeats):**
  - Model load `1.11 s`, process RSS `770.3–777.6 MiB` (`0.75–0.76 GiB`).
  - Single-query embedding latency: **64.37 ms median** (range `62.10–83.70 ms`).
  - 8-chunk batch (`199` tokens): **757.45 ms median** (range `745.36–786.10 ms`), **10.56
    chunks/s** (`262.7 tok/s`).
- **Side B — tuned CPU flags (`--embeddings --ubatch-size 2048 --batch-size 2048 -t 8 -tb 10 -c
  2048 --no-webui`, 5 alternating repeats):**
  - Model load `1.01 s`, process RSS `770.5–778.2 MiB` (`0.75–0.76 GiB`).
  - Single-query embedding latency: **72.45 ms median** (range `64.06–93.32 ms`). Ranges overlap
    Side A (`62.10–83.70 ms`), so single-query latency shows **no measurable difference
    (inconclusive)** between shipped and 8-thread flags.
  - 8-chunk batch (`199` tokens): **609.09 ms median** (range `594.15–612.27 ms`), **13.13
    chunks/s** (`326.7 tok/s`), `1.24x` faster than Side A with non-overlapping ranges.
- **Measured limiter (dedicated non-reported 12-second continuous 8-chunk batch profile on Side B,
  `/proc/<pid>/stat` + sysfs `cpufreq` + `x86_pkg_temp`):** `782.0%` median CPU (range
  `697.4–813.3%`; `774.0%` user, `6.5%` sys), P-cores `2,868.9 MHz` median (range
  `1,847.4–3,737.9 MHz`), E-cores `2,232.2 MHz` median (range `1,899.9–2,599.9 MHz`), package
  temperature `85.0°C` median (range `79.0–93.0°C`). Batch embedding is CPU-compute-bound rather
  than DRAM-bandwidth-bound.
- **End-to-end search latency, rotated binary codes & background CPU (2026-12-31):**
  Query embedding uses `~64 ms` of the 1-second p95 search latency budget (200,000 chunks). On
  2026-12-31, `kotev-store` upgraded `chunk_code` (migration 35) to deterministic Rademacher +
  10-stage Fast Walsh-Hadamard rotated binary codes (128 bytes/chunk, zero extra disk bytes) to
  preserve recall on anisotropic dense embeddings. On 5 alternating seeds of 20,000 high-anisotropy
  narrow-cone 1,024-dim vectors (100 reranked candidates), raw sign-bit BQ scored `26.80%` median
  Recall@10 (`26.80–27.20%`) and `27.80%` Recall@20 (`26.00–28.40%`), whereas FWHT-rotated BQ
  scored `100.00%` Recall@10 and `77.20%` Recall@20 (`77.00–77.60%`). On 3,000 anisotropic dense
  vectors (`fr_13_rotated_codes_preserve_recall_on_anisotropic_dense_vectors`), rotated BQ achieved
  `99.75%` Recall@20. Release-mode 200,000-chunk SQLCipher benchmarks with per-query `store.append()`
  cache invalidation measured: keyword `p95 = 658.93 ms` (`median 551.86 ms`), one-hot vector
  `p95 = 401.13 ms` (`median 275.92 ms`), and cold reopen `15.43 ms` + first query `225.61 ms`
  (noisy host load average `15.92–27.14`); a subsequent release run of the dense anisotropic
  200,000-vector full-corpus benchmark (`benchmark_dense_200_000_anisotropic_vectors_recall_and_p95`,
  500 reranked candidates) measured **`265/400` (`66.25%`)** full-corpus Recall@20 and
  `p95 = 177.13 ms` (`median 167.06 ms`, slowest `197.04 ms`; all under `1,000 ms`, excluding query
  embedding). Earlier baseline at lighter load
  (`7.17`) measured keyword `p95 = 272.95 ms`, vector `p95 = 271.65 ms`, reopen `7.13 ms` + first
  query `165.61 ms`. Background indexing with continuous `active_since` wall-time `CpuBudget`
  (`max_cpu_percent: Some(15)`) over 160 × ~5.1 KiB local files (`72ffe8ed`, 2 local debug runs,
  eliminating 10 ms `/proc/self/stat` tick-quantization noise on CI) measured **`13.0%`**
  (`0.450 s` CPU / `3.463 s` wall) and **`13.1%`** (`0.470 s` CPU / `3.577 s` wall), below the
  `< 20%` target; an earlier 35-byte stub run measured **`6.1%`** in release (`0.060 s` /
  `0.976 s`) and **`8.2%`** in debug (`0.110 s` / `1.347 s`). End-to-end production laptop A/B
  speedups remain inconclusive until the 8 GiB / 32 GiB laptops and 10+ real tenders are measured
  (`G-19`, `G-06`).
  A search still compares the whole vectors of the 500 passages with the closest rotated codes
  ([ADR-0095](adr/ADR-0095-a-short-code-chooses-which-passages-a-search-by-meaning-compares.md),
  [ADR-0099](adr/ADR-0099-rotated-binary-codes-continuous-cpu-pacing-telemetry-and-linear-pii.md));
  before ADR-0095 it compared every vector and took `3.3` to `3.9 s`.
- **Dense chunk batch limit, hybrid fallback latency and live retrieval check:** Under bare `--embeddings` (`512`-token
  default micro-batch), a dense 1,200-character EPC chunk (`640` tokens) failed with HTTP `400`;
  shipped `--embeddings --ubatch-size 2048 --batch-size 2048` returned HTTP `200` (`1,024` dims,
  `640` tokens). Against an 8-chunk EPC corpus with zero keyword overlap across 5 queries (4
  English paraphrases and 1 cross-lingual French query), `bge-m3` achieved **4/5 top-1** (**5/5
  top-2**), including ranking the English ISO 14001 waste/spill chunk first for the French query
  (`0.5594` cosine, `+0.1356` margin over rank 2). End-to-end Rust execution through
  `verify_model`, `llama_server_args`, `LlamaClient::embed`, `kotev_store::Store` (`float[1024]
  distance_metric=cosine`), and `kotev_heritage::hybrid_search` passed in
  `crates/kotev-heritage/tests/store_hybrid.rs`. On 2027-01-01, bounded per-tender
  `ClauseVectorCache` ([ADR-0101](adr/ADR-0101-bounded-clause-vector-cache-and-unified-doc-kind-gating.md))
  was benchmarked across 5 alternating pairs (`A1..B5`, `--no-embed-cache` vs cached) on
  `kotev-eval --set full --embed-url` against `bge-m3-q8_0.gguf` (CPU-only, `i7-1355U`, shipped
  `-t 6 -tb 10 -c 2048`, shared host load `9.40–22.56` with unrelated background processes paging
  `VmRSS` `773.3 → 374.7–413.7 MiB` in pairs 3–5): every run passed identically (`79/81`, `t03
  24/26`, `0` CWM, `0` errors); uncached `calls=60 texts=460` median `total_ms` **`145,185 ms`**
  (`126,633–482,157 ms`) dropped to cached `calls=25 texts=147` (**`-58.3%` calls**, **`-68.0%`
  texts**) median **`40,971 ms`** (`33,129–171,995 ms`), **`3.54×` faster** at median
  (`2.78×–3.82×` across all 5 pairs; exceeding `3.13×` text ratio is inferred — tokens are not
  logged — to reflect eliminating repeated longer clause quotes and 35 HTTP round-trips; absolute
  idle-laptop latency stays inconclusive pending `G-19`). The single cached 60-decoy check
  completed `calls=41 texts=125 ok=41 errors=0 total_ms=142142 run_ms=143158` (`57/60`, `0` new
  leaks, `VmRSS=769.5 MiB`, vs ADR-0100 uncached `calls=187 texts=1453 total_ms=222958`).

## Ethical considerations

- Tenders carry personal data: CVs, IDs and directors' details. It stays on the PC unless Mode B
  is on. Personal and Confidential labels block Mode B and trigger redaction.
- A fabricated or wrong "met" answer can disqualify a bid. The limits above and the decoy test
  exist for that reason.
- A busy Authority may accept suggestions without reading them. Each insertion is a tracked
  change with its source one click away, and Final Polish surfaces advisory automation-hygiene
  warnings on rapid-accept streaks (`>= 3` consecutive accepts under 2 seconds) or high Authority
  override ratios (`> 20%` with `>= 5` live requirements) in line with EU AI Act Article 14 and
  ISO/IEC 42001 human-oversight guidance.
- Local inference and embedding calls are instrumented via an in-store OpenTelemetry GenAI
  (`gen_ai.*`) ring buffer (`ai_telemetry_ring`, capped at 2,000 rows) recording only operation,
  active model ID, latency, token estimates, model-server process RSS (`/proc/<pid>/status` `VmRSS` on Linux, captured atomically with the client URL via `attach_mode_a_with_pids`), and fixed error class —
  never prompts, document prose, or file paths. Both `TelemetryGenerator` and `TelemetryEmbedder`
  populate it across generation, heritage indexing, Final Polish retrieval, and heritage search.
- The EU AI Act's Article 50 transparency duties apply from August 2026. Whether and how they
  apply to KotevIQ needs counsel's opinion
  ([ADR-0012](adr/ADR-0012-standards-baseline-november-2026.md)).

## Caveats and recommendations

- `BAAI/bge-m3` (MIT) replaced `EmbeddingGemma-300m` for embeddings ([ADR-0057](adr/ADR-0057-adopt-bge-m3-for-local-semantic-search.md)),
  so no model under the Gemma Terms of Use ships. `llama-server` uses BGE-M3's dense CLS head;
  exact lexical matching stays in SQLite FTS5 and merges via Reciprocal Rank Fusion (`RRF_K = 60`).
- Phi-4-mini has no official GGUF build. Review any conversion and pin its hash.
- Do not market local mode as the main experience until the three-laptop benchmark has run.
- The coverage check on a suggestion is rule-based and cannot read meaning. A sentence that
  reuses a source's own words to say something the source does not say passes it. The person
  who approves the insertion is the last check
  ([ADR-0025](adr/ADR-0025-rules-decided-while-fixing-the-second-review.md)).
- Update this card in the same pull request as any change to a model, a provider, a quota or a
  guardrail.
