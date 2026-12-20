---
status: accepted
date: 2026-12-20
decision-makers: engineering lead (an AI agent), requested by repository owner. Not yet reviewed by counsel or a second technical founder.
---

# Complete Milestones 1–4: end-to-end pilot wiring, field security UI, eval & AIBOM release readiness, chunked AEAD, PQ grant agility, and Sia S3d storage

## Context and Problem Statement

After merging the FDE & QA hardening pass (PR #3), an end-to-end requirements verification audit
against the specification (138 IDs) and December 2026 industry standards identified four
remaining milestone gaps separating the repository from pilot and general-availability readiness:

1. **Milestone 1 (Pilot Vertical Slice):** Three workspace crates (`kotev-worker-client`,
   `kotev-notify`, `kotev-licensing`) were not wired into `apps/desktop/src-tauri`; the Python
   worker did not yet accept `.zip` tender packs (`FR-01`) or expose `build_docx` (`FR-36`) and
   `redact_pii` (`C-13`) over JSON-RPC; `release_bid` was still a placeholder; `kotev-store`
   lacked the `ExternalSendLog` adapter, standby `reminder_log.device_id`, `success_log`,
   `in_app_alert`, `heritage_folder`, and `match_rating` tables; and no incremental read-only local
   folder walker existed for Heritage indexing (`FR-10`, `FR-11`, `FR-12`).
2. **Milestone 2 (Field Security & Operations UI):** No OS disk encryption check (`FR-101`), no
   local passcode lock with idle timeout (`FR-74`), and no unified Operations & Governance screen
   for tender intake/addendum upload, deadline confirmation, Q&A interrogation (`FR-97`), `.ics`
   calendar download (`FR-30`), signed audit log export (`C-14`, `FR-73`), Heritage folder
   configuration, or Success Log archiving (`FR-50`, `FR-98`).
3. **Milestone 3 (Eval, Packaging, AIBOM & Windows DPAPI):** `kotev-sectionalizer` missed
   non-colon table lead-ins (`t02 R27–R31`) and standalone guarantee tables (`t03 R35–R39`),
   treated `"Form E."` as a personal initial, and treated document-framing acronyms (`RFP`/`ITT`)
   as mandatory clause anchors in `interrogate::answer`; `release-build.yml` and `release.yml`
   contained hard `exit 1` blockers without a PyInstaller worker spec, CycloneDX 1.7 AIBOM
   exporter, or confirmed Cosign v3 signing invocation; optional worker libraries lacked recorded
   SPDX licences; and `windows_dpapi.rs` lacked explicit buffer zeroization and a Windows unit
   test.
4. **Milestone 4 (Crypto Agility, Sia Production Storage & Typed Specta):** `kotev-crypto`
   encrypted section objects only in a single AEAD shot (`KIQ1`) and lacked a versioned PQ
   hybrid key-grant scheme (`ADR-0055`); `services/workpack-api` used a single global commit lock
   in `FsStore`, read `registry.json` only once at startup, lacked Prometheus `/metrics`, and had
   no live network `SiaBlobClient` adapter for production Sia storage (`ADR-0056`); and
   `tauri-specta` TypeScript export in `shell.rs` failed on raw `serde_json::Value` / `i64`.

## Decision Outcome

Implement all four milestones across the workspace while keeping zero regressions on every merge
gate (`cargo deny`, `osv-scanner`, `check-boundaries.mjs`, `check-doc-pointers.mjs`, `jscpd`,
`knip`, `depcruise`, Vitest + axe WCAG 2.2 AA, and loopback-only desktop tests):

1. **End-to-end pilot wiring:**
   - Extend `worker/kotev_worker/{builtin.py,rpc.py}` and `worker/schema/` with safe `.zip`
     extraction (64 MiB cap, encrypted entry reporting, path-traversal rejection) and JSON-RPC
     `build_docx` + `redact_pii`; expose both in `crates/kotev-worker-client`.
   - Add SQLite migration `0014_pilot_wiring.sql` and `crates/kotev-store/src/pilot.rs`
     implementing `ExternalSendLog`, standby `reminder_log.device_id`, `success_log`,
     `in_app_alert`, `heritage_folder`, and `match_rating`.
   - Wire `kotev-worker-client`, `kotev-notify`, and `kotev-licensing` into
     `apps/desktop/src-tauri`, implement incremental read-only Heritage indexing
     (`src/indexer.rs`), real `release_bid` approval sealing + tracked-changes `.docx` emission,
     `.ics` export, in-app alert evaluation (`N-01..N-20`), and outcome/Success Log archiving.
2. **Field security & Operations UI:**
   - Add `disk_encryption.rs` (`FR-101`), `app_lock.rs` (`FR-74`, 200,000-round salted SHA-256
     KDF, constant-time verify, idle timeout), and `operations.rs` with 12 Tauri IPC commands
     enforced by `apps/desktop/isolation/index.js` and `permissions/windows.toml`.
   - Add `OperationsScreen.tsx` (EN/FR parity, WCAG 2.2 AA, zero axe violations) to
     `apps/desktop/src/features/operations/`.
3. **Eval, AIBOM, release pipelines & Windows DPAPI:**
   - Add general non-colon table lead-in detection, standalone specification/guarantee table
     extraction, form-label sentence splitting, procurement-framing stopword/acronym handling,
     and an explicit 5-department + strict `pass_fail` LLM system prompt in
     `crates/kotev-sectionalizer`, lifting full-set mandatory recall from `88.0%` (`95/108`) to
     `97.2%` (`105/108`) and answer accuracy from `58.0%` (`47/81`) to `63.0%` (`51/81`) with
     `23/23` decoys and `0` confident wrong `"met"`. Tighten `KNOWN` in `eval/tests/smoke.rs`.
   - Add `worker/kotev-worker.spec` and `scripts/export-aibom.mjs` (CycloneDX 1.7 JSON AIBOM),
     record verified SPDX licences for optional worker libraries in
     `governance/ai_risk_manifest.yaml`, and wire both into `.github/workflows/release-build.yml`.
   - Unblock `.github/workflows/release.yml` using Cosign v3.1.6's native Sigstore bundle format
     (`--new-bundle-format=true --use-signing-config=true --bundle`), superseding ADR-0017's
     public-log restriction for public installer SHA-256 digests (zero client data) so operators
     can verify release bundles independently online or offline.
   - Zeroize the WinRT byte slice copy in `apps/desktop/src-tauri/src/secrets/windows_dpapi.rs`
     and add a Windows DPAPI roundtrip test executed on `verify (windows-2025)`.
4. **Crypto agility, production Sia storage (`SiaS3dClient`), and typed Specta export:**
   - Add streaming/chunked AEAD `KIQ2` (`seal_object_chunked`, 64 KiB chunks with derived
     per-chunk nonces and `(workpack_id, epoch, chunk_size, chunk_count, chunk_index, is_final)`
     AAD) in `crates/kotev-crypto/src/object.rs` while retaining `KIQ1` compatibility.
   - Add `GrantScheme` (`X25519HpkeV1`, `HybridXWingV2`) and `combine_hybrid_shared_secret` in
     `crates/kotev-crypto/src/grant.rs` per ADR-0055.
   - Implement production Sia storage in `services/workpack-api/src/sia_s3d.rs` (`SiaS3dClient`
     implementing `SiaBlobClient` over AWS SigV4 HTTP(S) to Sia's `S3d` / `renterd` gateway
     behind `SiaStore::open`), wired as `KOTEV_STORE=sia` / `sia-s3d` alongside `sia-sim` and
     `fs`, with zero new external crates so `cargo deny` remains 100% green.
   - Upgrade `services/workpack-api` with per-Work-Pack commit locks in `FsStore`, hot-reloading
     `RegistrySource`, and aggregate Prometheus counters at `GET /metrics`.
   - Wrap Tauri IPC replies/timestamps in `shell.rs` with `specta_typescript::Unknown` and
     `specta_typescript::Number` so `tauri-specta` exports all 30 commands cleanly without
     `BigInt` refusal.

## Consequences

- Good, because all 16 workspace crates are composed into `apps/desktop/src-tauri` and verified
  end-to-end across desktop Rust, Python worker, React/Zod UI, and hosted Sia storage.
- Good, because production Sia decentralized storage works out of the box through Sia's `S3d` /
  `renterd` gateway with AWS SigV4 signing and SHA-256 tamper rejection while avoiding
  `sia_storage`'s unresolved `cargo deny` blockers (`ADR-0056`).
- Good, because release workflows are unblocked with a concrete PyInstaller spec, CycloneDX 1.7
  AIBOM export, and verified Cosign v3 bundle attestation.
- Neutral, because production release signing still requires configuring the protected `release`
  environment secrets (`TAURI_SIGNING_PRIVATE_KEY`, `COSIGN_KEY`) and cloud HSM Authenticode
  signing in GitHub Actions, and real non-synthetic pilot tenders are still required for
  held-out accuracy validation.

## Confirmation

- `worker/tests/test_rpc.py` (110/110), `crates/kotev-worker-client/tests/real_worker.rs`,
  `crates/kotev-store/tests/pilot.rs`, `apps/desktop/src-tauri/tests/pilot_vertical_slice.rs`.
- `apps/desktop/src/features/operations/operations.test.tsx`, `apps/desktop/src/bindings/isolation.test.ts`,
  `apps/desktop/src/app/app.test.tsx` (EN & FR axe WCAG 2.2 AA, coverage >= 90% stmts / 80% branches).
- `crates/kotev-sectionalizer/tests/scan.rs`, `crates/kotev-sectionalizer/tests/interrogate.rs`,
  `eval/tests/smoke.rs`, `scripts/export-aibom.test.mjs`.
- `crates/kotev-crypto/src/object.rs`, `crates/kotev-crypto/src/grant.rs`,
  `services/workpack-api/tests/sia_s3d.rs`, `apps/desktop/src-tauri/src/shell.rs`.
