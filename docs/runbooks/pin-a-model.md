# How to pin a model so the app will load it

Use this guide when you have chosen a generation or embedding model and want KotevIQ to run it.
Until a model is pinned, the app refuses to load it: any entry in the model manifest whose hash is
unset is a refusal, not a skipped check
([ADR-0019](../adr/ADR-0019-keyword-search-until-a-permissive-embedding-model-is-pinned.md),
[ADR-0057](../adr/ADR-0057-adopt-bge-m3-for-local-semantic-search.md)).

**Status.** `Qwen3-8B-Q4_K_M.gguf` (16 GB generation, Apache-2.0) and `bge-m3-q8_0.gguf`
(multilingual semantic search embeddings, MIT, [ADR-0057](../adr/ADR-0057-adopt-bge-m3-for-local-semantic-search.md))
are pinned in `crates/kotev-ai/src/manifest.rs`; the 8 GB and 32 GB generation tiers stay unpinned.
Shipping model files inside a signed update bundle is **not available yet**: for now the file is
placed on the PC by hand.

## Before you start

You need:

- the model file in GGUF format, downloaded from its publisher's own repository;
- the publisher's licence text for that exact model;
- a checkout of this repository with `scripts/verify.sh` passing.

## Record the licence first

1. Read the licence. If it is not MIT, Apache-2.0 or BSD, stop and ask counsel. Do not pin a
   model under the Gemma Terms of Use without a written decision
   ([ADR-0011](../adr/ADR-0011-model-and-data-licences.md)).
2. Add or update the model's row in `docs/MODEL_CARD.md` with its name, publisher, licence and
   the date you checked.
3. Add or update its entry in the `aibom_inventory` of `governance/ai_risk_manifest.yaml`.

## Take the fingerprint

1. Compute the SHA-256 and the size of the file:

	sha256sum <model>.gguf
	stat --format=%s <model>.gguf

   On Windows, in PowerShell:

	Get-FileHash -Algorithm SHA256 .\<model>.gguf
	(Get-Item .\<model>.gguf).Length

2. Compare the SHA-256 with the value the publisher lists for that file. If they differ, stop:
   the download is corrupt or it is not the publisher's file.

## Pin it

1. Open `crates/kotev-ai/src/manifest.rs` and find the entry for the model's role and tier.
2. Replace `Pin::Unset` with `Pin::Sha256 { hex: "<64 hex characters>", size_bytes: <size> }`.
3. Put the same hash in the model's `aibom_inventory` entry.
4. Run the gates:

	scripts/verify.sh

5. Run the evaluation with the model serving locally via `kotev-eval --set full --verify-model <file.gguf> --llama-url http://127.0.0.1:<port>` (for generation models) or `cargo test -p kotev-heritage --test store_hybrid -- --ignored` (for the embedding model).
6. Open a pull request. A model change is an AI system change, so the model card, the risk
   manifest and this manifest entry go in the same pull request.

## Check it loads

1. Place the file where the app looks for models. The folder must be writable only by the
   installer, because the hash is checked before the model server opens the file.
2. Start the app. A file whose hash or size differs from the pin is refused with a "model hash"
   error and the model server does not start.

## If the app refuses a model you pinned

- "model hash unset": the manifest entry still says `Pin::Unset` in the build you are running.
- "model size mismatch" or "model hash mismatch": the file on the PC is not the file you pinned.
  Download it again from the publisher. Never edit the pin to match an unknown file.
