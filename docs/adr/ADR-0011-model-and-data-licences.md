---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Record each model's and dataset's licence before it ships

## Context and Problem Statement

KotevIQ ships model files in a signed model pack and public reference material in a signed
Reference Library. The specification tracks code licences through `cargo-deny` and says model
licences are tracked separately, but it does not say how. Its embedding model, EmbeddingGemma, is
not under a permissive licence: the Gemma Terms of Use add use restrictions that flow down to
whoever receives the model. A product sold to clients cannot ship a model whose terms it has not
read. How do we choose and track model and data licences?

## Considered Options

- A licence record per model and per dataset in the AI bill of materials, written before the item
  ships, with non-permissive terms needing counsel's opinion and a founder decision.
- Treat model files like code and run them through the `cargo-deny` allow-list.
- Leave licences to the release checklist.

## Decision Outcome

Chosen option: a licence record per item in `governance/ai_risk_manifest.yaml`
(`aibom_inventory`), because models and datasets are not Cargo packages, and the record must sit
next to the item's version and hash.

The rule: a model, model file or dataset ships only after its entry records the supplier, the
licence, the exact version and the SHA-256 of the shipped file. An item whose licence is not on
the code allow-list ([`deny.toml`](../../deny.toml)) needs counsel's opinion and a founder
decision, recorded in a new ADR.

Candidates on 2026-11-26. The first four rows are the entries of `MANIFEST` in
`crates/kotev-ai/src/manifest.rs`, none of which has a pinned hash yet:

| Role | Candidate | Licence | Status |
|---|---|---|---|
| Generation, 8 GB laptops | Phi-4-mini, `Phi-4-mini-instruct-Q4_K_M.gguf` | MIT | Candidate. No official GGUF build exists, so a conversion must be reviewed and pinned by its own hash. |
| Generation, 16 GB laptops | Qwen3-8B, `Qwen3-8B-Q4_K_M.gguf` | Apache-2.0 | Candidate. The three-laptop benchmark decides the default (ADR-0008, decision 5). |
| Generation, Authority with 32 GB or a GPU | Qwen3-14B, `Qwen3-14B-Q4_K_M.gguf` | Apache-2.0 | Candidate in the code. The specification names Gemma 4 12B for this tier, which is also Apache-2.0. The benchmark decides between them. |
| Embeddings | EmbeddingGemma-300m, `embeddinggemma-300m-Q8_0.gguf` | Gemma Terms of Use (`LicenseRef-Gemma-Terms-of-Use`), not permissive, with flow-down terms | Blocked until counsel reviews the terms. |
| Embeddings, alternative | embeddinggemma-2 | Apache-2.0 | Untested in llama.cpp. Needs the evaluation suite before it can replace the first choice. |
| Document parsing | Docling 2.153.0 | MIT | In `worker/uv.lock` as an optional extra. |
| Page layout | `docling-layout-heron` | Apache-2.0 | Pinned in `worker/models.json` ([ADR-0067](ADR-0067-the-worker-carries-the-models-that-read-a-pdf-and-downloads-none.md)). |
| Tables | TableFormer, from `docling-models` | CDLA-Permissive-2.0 and Apache-2.0 | Pinned in `worker/models.json`. Counsel reviews the first licence before a release. |
| Hard-page document model | Granite-Docling-258M | not yet recorded | Optional. Licence to record before it ships. |
| OCR | RapidOCR 3.10.0 with ONNX Runtime 1.32.0, and three PaddleOCR models | Apache-2.0, and MIT for ONNX Runtime | Models pinned in `worker/models.json`. |
| Personal-data detection | presidio-analyzer 2.2.366 with a small spaCy model | not yet recorded | Optional extra. The worker uses it only when the model is installed, and no installer carries the model. Licences to record before one does. |
| Inference engine | llama.cpp `llama-server` | MIT | Build not pinned yet. |

Datasets follow the same rule. The Reference Library (FR-94) ships public standards and
regulations. Many standards bodies forbid redistribution of their texts, so each item records
its licence and its right to redistribute before it enters a bundle.

Two limits hold whatever the model: no model is trained or fine-tuned on client data, and
nothing is shared between organisations ([model card](../MODEL_CARD.md)).

## Consequences

- Good, because a client's IT team can read every model's licence in the AI bill of materials.
- Bad, because the specification's first-choice embedding model is blocked. The pilot either gets
  counsel's opinion on the Gemma Terms of Use or tests embeddinggemma-2 in llama.cpp first.
- Bad, because Phi-4-mini has no official GGUF build. Someone must review a conversion, ours or a
  community one, and pin its hash.

## Confirmation

- `node scripts/requirements-report.mjs` fails if a `verified_by` entry in the manifest names a
  test that does not exist.
- The release job must refuse a model pack whose files are not listed with a SHA-256 in
  `aibom_inventory`. That check does not exist yet, because the model pack is not built.
