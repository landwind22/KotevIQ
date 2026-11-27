# Model card: the language models in KotevIQ

This card follows the sections of Mitchell et al., "Model Cards for Model Reporting" (2019). KotevIQ
trains no model. It runs third-party open models on the user's PC and, only if an organisation
turns it on, a cloud model (Mode B). This card covers how KotevIQ uses each model, the limits it
puts on them, and how they are evaluated.

**Status on 2026-11-26.** No default model is chosen, no model file is pinned by hash, and no
evaluation has run. Every number below is a target from the specification, not a measurement.

## Model details

| Role | Candidate | Runs where | Licence |
|---|---|---|---|
| Generation, 8 GB laptops | Phi-4-mini (`Phi-4-mini-instruct-Q4_K_M.gguf`) | `llama-server` on the PC | MIT |
| Generation, 16 GB laptops | Qwen3-8B (`Qwen3-8B-Q4_K_M.gguf`) | `llama-server` on the PC | Apache-2.0 |
| Generation, the Authority's PC (32 GB or a GPU) | Qwen3-14B (`Qwen3-14B-Q4_K_M.gguf`). The specification also names Gemma 4 12B (Apache-2.0). | `llama-server` on the PC | Apache-2.0 |
| Embeddings | EmbeddingGemma-300m (`embeddinggemma-300m-Q8_0.gguf`). Blocked on its licence; embeddinggemma-2 is the alternative. | `llama-server` on the PC | Gemma Terms of Use (not permissive). embeddinggemma-2: Apache-2.0. |
| Optional, hard document pages | Granite-Docling-258M | The parsing worker on the PC | Not recorded yet |
| Mode B, optional | An open-weight model on the client's own server, or a commercial API the client chooses | Off the PC, only after counsel's opinion | The provider's contract |

- KotevIQ picks the generation model from the PC's hardware tier at first run.
- `llama-server` is a sidecar that listens on 127.0.0.1 on a random port with a per-session key,
  and stops when the app exits.
- Each model file is pinned by size and SHA-256 in `crates/kotev-ai/src/manifest.rs`. A file
  whose hash is not pinned refuses to load. Today no hash is pinned.
- Licences, suppliers and hashes are recorded in the AI bill of materials,
  [`governance/ai_risk_manifest.yaml`](../governance/ai_risk_manifest.yaml), and the licence
  rule is [ADR-0011](adr/ADR-0011-model-and-data-licences.md).

## Intended use

KotevIQ uses a model for three jobs:

1. **Classify requirement candidates.** Rules find candidate clauses in a tender ("shall",
   "must", returnable-document tables). The model fills fixed JSON fields for each: department,
   mandatory or not, pass/fail or not, condition.
2. **Suggest short insertions in Final Polish.** The model drafts a sentence from sources it is
   given. The Authority accepts or rejects each suggestion as a tracked change.
3. **Embed text** for meaning-based search over the key holder's own files on their PC.

The users are bid teams in EPC, oil and gas, and infrastructure: department leads, the Bid
Manager and the Authority.

Out of scope: deciding whether a requirement is met, writing or submitting a bid without a
person approving it, answering anything not grounded in the tender or the organisation's own
documents, legal advice, and any use that combines data from two organisations.

## Hard limits

These hold whatever the model outputs. Each has a test or a type behind it
([threat model](architecture/threat-model.md), section B3).

- **The model never sets a status.** A requirement is "met" only with attached, unexpired
  evidence or a logged Authority reason (C-04). Model text cannot change that.
- **Output is schema-constrained and verified.** Grammar constraints hold the output to a JSON
  Schema, the app parses it strictly, and it refuses anything off-schema or oversized. Every
  extracted quote must appear word for word on its cited page (C-03). Every suggestion must cite
  sources it was given. Every figure with its unit, every named body or client, and at least half
  the key words of every claim must appear in a cited source (C-09).
- **Dated facts go stale by default.** A price older than 90 days, a headcount or an undated
  certificate older than 365 days, or a project value older than five years is flagged. A source
  with no date is always stale for a dated fact. The Authority can change the limits (FR-92).
- **Document text is data, not instructions.** It goes only into the user turn of the prompt.
- **Nothing is trained on client data.** No model is trained or fine-tuned on anything a client
  loads.
- **Nothing is shared between organisations.** Each PC's index stays on that PC. Suggestions
  draw only on the organisation's own record and on public reference material labelled
  "external".
- **Mode B is off by default.** A send needs every condition of C-13, and an organisation can
  lock its installation to local models only. A permit covers only the excerpt the user
  confirmed and the provider record the organisation verified, lives 60 seconds and is spent by
  one send. Beside the excerpt, only text fixed in the product reaches the provider, and the
  send is logged before it leaves.

## Factors

Results are expected to vary with:

- the hardware tier, which decides the model and its speed;
- whether the tender is digital or scanned (OCR quality);
- the tender's language. Extraction rules and tests exist for English. Whether pilots bring
  French, Arabic or Portuguese tenders is an open question in the specification;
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
| Compliance Rail against the blind evaluators' scores | Within a gap the founders agree |
| Search latency over 200,000 text chunks | Under 1 second at the 95th percentile † |
| Background indexing CPU | Under 20%, paused on battery or when the user is active † |
| Generation speed on each hardware tier | Measured on three reference laptops; no target set |

## Evaluation data

A golden set of 10 or more real tenders, including scanned tenders and lost bids, run through
the plan's blind protocol. The smoke set runs on every pull request and the full set on every
release. Phase 0 collects the first three: one lost, one won and one scanned.

**Not running yet.** The harness in `eval/` is being written and no real golden tender is in the
repository, so the merge gate does not include the evaluation smoke set.

## Training data

KotevIQ trains nothing. The base models' training data is described by their suppliers. This
card has not reviewed those descriptions.

## Quantitative analyses

None yet. Nothing in this card has been measured on real tenders or real laptops. The
specification cites a third-party estimate of 8 to 15 tokens per second for Qwen3-8B at Q4 on a
16 GB laptop without a GPU. KotevIQ has not measured it. The three-laptop benchmark decides the
default model (ADR-0022, decision 5).

## Ethical considerations

- Tenders carry personal data: CVs, IDs and directors' details. It stays on the PC unless Mode B
  is on. Personal and Confidential labels block Mode B and trigger redaction.
- A fabricated or wrong "met" answer can disqualify a bid. The limits above and the decoy test
  exist for that reason.
- A busy Authority may accept suggestions without reading them. Each insertion is a tracked
  change with its source one click away.
- The EU AI Act's Article 50 transparency duties apply from August 2026. Whether and how they
  apply to KotevIQ needs counsel's opinion
  ([ADR-0012](adr/ADR-0012-standards-baseline-november-2026.md)).

## Caveats and recommendations

- EmbeddingGemma's Gemma Terms of Use are not permissive and pass terms down to recipients. Do not
  ship it until counsel has reviewed them. embeddinggemma-2 is Apache-2.0 but untested with
  llama.cpp.
- Phi-4-mini has no official GGUF build. Review any conversion and pin its hash.
- Do not market local mode as the main experience until the three-laptop benchmark has run.
- The coverage check on a suggestion is rule-based and cannot read meaning. A sentence that
  reuses a source's own words to say something the source does not say passes it. The person
  who approves the insertion is the last check
  ([ADR-0025](adr/ADR-0025-rules-decided-while-fixing-the-second-review.md)).
- Update this card in the same pull request as any change to a model, a provider, a quota or a
  guardrail.
