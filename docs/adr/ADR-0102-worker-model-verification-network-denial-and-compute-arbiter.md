---
status: accepted
date: 2027-01-01
decision-makers: AI agent, for the repository owner to review
---

# Verify worker model weights at runtime, block worker IP sockets, and arbitrate local RAM

## Context and Problem Statement

An architectural audit of KotevIQ's local OCR and document-parsing pipeline (`ADR-0067`) found
three supply-chain, isolation, and memory-safety gaps in Stage 1:

1. **No runtime SHA-256 verification of worker models (`AIR-06` / `OWASP LLM04:2026`).**
   `worker/fetch_models.py` verified weights at build time only; `docling_backend.available()`
   checked only `MODELS.is_dir()`, so tampered `.onnx` or `.safetensors` files in an installed
   worker directory would load silently.
2. **Process-level network defense & hostile-image bounds.** Offline parsing relied solely on
   `HF_HUB_OFFLINE=1` / `TRANSFORMERS_OFFLINE=1` environment variables and test monkeypatches
   rather than blocking IP socket creation and DNS resolution at worker startup, and image decoding
   did not set an explicit `PIL.Image.MAX_IMAGE_PIXELS` cap.
3. **Unbounded worker RSS alongside local generation.** Every desktop call constructed a fresh
   `WorkerClient` without sharing, idle eviction, or mutual exclusion against `llama-server`
   (`Qwen3-8B` uses `8.2–8.9 GiB` RSS in [Model card](../MODEL_CARD.md); OCR worker peak RSS on
   pilot laptops remains unmeasured pending `G-19`), and `Remembering` kept the last parsed
   `Document` resident in Python RAM indefinitely after `parse_file`.

## Considered Options

- **Option A — Leave worker model checking to build time and rely on env vars:** leaves runtime
  tampering (`AIR-06`), decompression bombs, and 8/16 GiB RAM collisions open.
- **Option B — Add the full PaddlePaddle C++ runtime + OS container sandbox:** duplicates ML
  runtimes inside the `1.9 GB` unpacked worker bundle and fails on unprivileged user-namespace
  restrictions across corporate Linux laptops.
- **Option C — Runtime fail-closed manifest verification + Python socket denial + shared
  idle-evicting `WorkerClient` with RAM-tier mutual exclusion:** closes all three gaps with zero
  new dependencies and zero runtime bloat.

## Decision Outcome

Chosen option: **Option C**.

1. **Fail-closed runtime model verification (`worker/kotev_worker/verify_models.py`,
   `worker/models.json`, `worker/fetch_models.py`, `worker/kotev_worker/docling_backend.py`,
   `scripts/export-aibom.mjs`).**
   - `verify_folder(folder, manifest_path)` validates `worker/models.json` entries (safe relative
     paths, 64-hex SHA-256, optional positive `bytes`), rejects symlinks on intermediate parents
     and target files (`symlink_escape`), verifies byte size before hashing (`size_mismatch`),
     checks streaming SHA-256 via `hmac.compare_digest` (`hash_mismatch`), and raises fixed
     reason codes only (never paths or file content).
   - `docling_backend.available()` fails closed to office-only `DoclingBackend(None)` on any
     verification failure, logging only `err.reason`.
   - `worker/models.json` records verified exact byte sizes for
     `docling-layout-heron/model.safetensors` (`171,658,996`) and
     `tableformer_accurate.safetensors` (`212,758,388`); `bytes` remains optional for the
     remaining six entries until checked at fetch time.
   - `worker/kotev-worker.spec` bundles `models.json` and `kotev_worker.verify_models` so the
     PyInstaller binary verifies weights identically to source runs.
   - `scripts/export-aibom.mjs` verifies bidirectional hash and filename-basename parity between
     `worker/models.json` weights (`.safetensors` / `.onnx`, case-insensitive) and shipped entries
     in `governance/ai_risk_manifest.yaml` (`aibom_inventory`) whenever the default manifest is
     read (whether implied or passed explicitly).
   - `docling_backend.py` enforces `MAX_IMAGE_PIXELS = 40_000_000` before `.pdf`, Office, and
     image conversions (note Pillow raises `DecompressionBombError` at `2×` = 80 MP for embedded
     PDF/Office images, whereas standalone image files are rejected strictly above 40 MP), caps
     multi-frame images at `MAX_PAGES` frames, checks every frame, closes frame handles via context
     managers, and returns `Document.unreadable()` on `DecompressionBombError`,
     `UnidentifiedImageError`, `OSError`, or `EOFError`.
2. **Offline socket denial & cache release (`worker/kotev_worker/rpc.py`,
   `worker/kotev_worker/parse.py`).**
   - `block_network()` runs idempotently at `rpc.main()` startup, subclassing `socket.socket` with
     CPython's `(-1, -1, -1, None)` defaults and raising `PermissionError("worker network disabled")`
     when `fileno is None` for default/`-1`, `AF_INET`, `AF_INET6`, or `AF_PACKET` (where defined),
     as well as on `socket.getaddrinfo`, `socket.create_connection`, `socket.gethostbyname`,
     `socket.gethostbyname_ex`, `socket.gethostbyaddr`, and `socket.getnameinfo`, while preserving
     `AF_UNIX` and `fileno` wrapping for local runtime internals.
   - `Remembering.forget()` clears the cached `Document` in a `finally` block inside
     `parse_file` (with backend resolution outside `try`) and on `Refusal("too_large")` inside
     `_read_with_backend`, preserving the `preflight -> parse` cache hit while releasing memory
     immediately afterward or on oversized refusals.
3. **Shared idle-evicting `WorkerClient` & RAM-tier arbitration
   (`crates/kotev-worker-client/src/client.rs`,
   `apps/desktop/src-tauri/src/{mode_a,app,analytics,reminders,ceremonies}.rs`).**
   - `WorkerClient` adds `with_idle_timeout`, `stop_worker`, non-blocking `try_stop_worker` and
     `evict_if_idle` (`try_lock` so background ticks and repeated lock checks never stall behind an
     active parse; poisoned locks recover cleanly), and `is_worker_running`. `stop_worker`,
     `try_stop_worker`, and `evict_if_idle` return `true` only when a live child process was
     stopped.
   - `mode_a.rs` defines `detected_hardware_tier()` (cached in `OnceLock<Tier>`; reads
     `/proc/meminfo` on Linux and defaults to `Tier::Ram16Gb` on non-Linux hosts),
     `worker_idle_timeout_for(tier)` (`60 s` on 8 GiB, `120 s` on 16 GiB, `300 s` on 32 GiB), and
     `worker_conflicts_with_generator(tier)` (`true` on 8 GiB and 16 GiB).
   - `App` holds one shared `Arc<WorkerClient>` in `OnceLock<Arc<WorkerClient>>` (`worker_slot`),
     stopping the worker on unlocked-to-sealed transitions (and calling non-blocking
     `try_stop_worker()` on repeated already-sealed checks so Lock Screen polling never blocks on
     `WorkerClient::session`), plus `clear_shredded` and `destroy_local_data_view`.
     `WindowTick::start` calls `app.evict_idle_worker()` on each unlocked tick outside locks and
     skips spawning `kotev-indexing` while `generation_conflicts_with_worker()` is true.
   - `TelemetryGenerator::generate_json` acquires `App::begin_generation()` (`GenerationTurn`),
     tracking `active_generators` and stopping the worker on 8/16 GiB tiers while both
     `index_heritage_folders_while_idle` and `index_changed_heritage_file` (used by `HeritageWatch`)
     yield when `generation_conflicts_with_worker()` is true; read-only `generator_client()`
     probes (such as `views.rs` readiness checks) never evict the worker. Foreground user actions
     (`assemble_bid_pack`, tender intake, `redact_pii`) still run on demand, and `stop_worker()`
     on a lock transition or active generation waits for an in-flight `WorkerClient::session` RPC.

## Consequences

- Good, because tampered, wrong-size, missing, or symlink-escaped worker models fail closed
  before loading, closing the `AIR-06` runtime parity gap with `crates/kotev-ai/src/manifest.rs`.
- Good, because worker processes deny IP socket creation and DNS at runtime, bound image decoding
  to 40 MP, release parsed documents immediately after `parse`, and evict cleanly before local
  generation on 8/16 GiB laptops.
- Neutral, because OS-level Linux seccomp/`unshare(CLONE_NEWNET)` sandboxing, per-page OCR
  confidence/bbox wire schema v2, table-aware Heritage chunking, and critical-field review flags
  are sequenced into subsequent stages (Stages 2–3). CI's `read-pdfs` jobs on Ubuntu and Windows
  run `worker/tests/test_docling.py` (which validates `verify_folder` against real models) and
  `worker/tests/smoke_packaged.py` (which runs the frozen worker through `rpc.main()` and
  validates real Docling/RapidOCR compatibility with both `verify_folder` and `block_network`).

## Confirmation

- `test_owasp_llm03_worker_valid_manifest_verifies_and_returns_digest`
- `test_owasp_llm03_worker_tampered_model_refused`
- `test_owasp_llm03_worker_wrong_size_refused_before_hashing`
- `test_owasp_llm03_worker_missing_file_and_symlink_escape_refused`
- `test_owasp_llm03_docling_available_fails_closed_on_tampered_model`
- `test_verify_manifest_rejects_duplicates_and_non_canonical_paths`
- `test_decompression_bomb_image_returns_unreadable`
- `test_multiframe_image_exceeding_pixel_budget_on_later_frame_returns_unreadable`
- `test_remembering_reuses_preflight_then_releases_after_parse`
- `test_remembering_releases_oversized_document_on_too_large_refusal`
- `test_worker_subprocess_blocks_ip_sockets_and_dns`
- `worker_client_stop_worker_terminates_child_and_respawns_on_next_call`
- `worker_client_evict_if_idle_stops_worker_only_after_idle_timeout`
- `tier_policy_sets_idle_timeouts_and_generator_mutual_exclusion`
- `generation_turn_evicts_worker_only_on_conflicting_ram_tiers`
- `app_worker_client_reuses_single_shared_worker_and_stops_on_lock`
