---
status: superseded by ADR-0057
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Ship keyword search only until a permissively licensed embedding model is benchmarked and pinned

## Context and Problem Statement

The specification recommends EmbeddingGemma (308M) for the meaning-based half of Heritage Search.
[ADR-0011](ADR-0011-model-and-data-licences.md) records that EmbeddingGemma-300m is under the
Gemma Terms of Use, which is not a permissive licence and carries terms that flow down to anyone
KotevIQ redistributes it to. Every model entry in `crates/kotev-ai/src/manifest.rs` has an unset
hash, and an unset hash refuses to load. Which embedding model ships, and what does search do
until one is chosen?

## Considered Options

- Ship keyword search only for now. Choose the embedding model in the three-laptop benchmark from
  candidates with a permissive licence.
- Ship EmbeddingGemma-300m and accept the Gemma Terms after counsel reads them.
- Ship `embeddinggemma-2` (Apache-2.0) now, untested in llama.cpp.
- Ship `bge-m3` (MIT), which the specification names as the stronger but heavier alternative.

## Decision Outcome

Chosen option: keyword search only until a permissive model is benchmarked and pinned, because
no candidate is both cleared and tested, and keyword search already works with no model at all.

- Heritage Search runs on FTS5 alone when no embedder is configured.
  `kotev_heritage::hybrid_search` takes the embedder as an option, and fusion with a single
  ranked list is that list.
- The benchmark on the three reference laptops compares `embeddinggemma-2` and `bge-m3` for
  recall on the pilot's own documents, memory and indexing time. The winner is pinned by hash.
- EmbeddingGemma-300m does not ship unless counsel accepts the Gemma Terms in writing and a
  record supersedes this one.
- The same rule covers the generation models. A model ships only after its licence is recorded,
  its file is pinned by SHA-256 and size, and the evaluation suite has run with it.
  [How to pin a model](../runbooks/pin-a-model.md) is the procedure.

## Consequences

- Good, because nothing with licence terms that bind KotevIQ's clients ships by default.
- Good, because the first builds need no model download to index and search.
- Bad, because keyword search misses a document that states a requirement in other words. The
  pilot's count of "useful and forgotten" documents (FR-105) will be lower until a model is
  pinned.
- Bad, because the hybrid path is tested only with made-up vectors. No real embedding model has
  run against the index.
- Revisit when the benchmark has results, or when counsel has read the Gemma Terms.

## Confirmation

- `owasp_llm03_a_tampered_model_is_refused` and the unset-hash tests in
  `crates/kotev-ai/tests/manifest.rs` show that an unpinned model does not load.
- The search tests in `crates/kotev-heritage/tests/search.rs` cover keyword-only and fused
  ranking.
- `docs/MODEL_CARD.md` and `governance/ai_risk_manifest.yaml` list every model as unpinned.
