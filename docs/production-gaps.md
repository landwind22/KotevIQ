# Production gaps

KotevIQ is not ready for production, and not yet ready for a pilot on a real tender. This page lists
what is missing, how each gap was found, who can close it, and what closes it.

It describes 2 January 2027: `main` at `24bd056e` (PR #41, Stages 0–4, Phases 1–3, and `G-25` Batch 4a complete: French extraction, principled evaluation cleanup, hosted team objects, Reference Library v1 + signed update notices, gated hybrid matching, worker verification/network denial, OCR provenance & review UI, worker-backed `kotev-eval`, superseded policy detection, worker-backed draft quoting, printed CI OCR metrics, structured EN/FR alert/view codes, portable encrypted Authority decision trail closing `G-38` per [ADR-0108](adr/ADR-0108-portable-authority-decision-trail-across-handover.md), and `135` `G-25` mutation survivors burned down), plus Batch 4b (`state.rs` `27 -> 0`) on `feat/g25-mutation-burndown-state`. The end of this page
names the closed gaps.

**Who** names the only party that can finish the gap. "Owner" is the repository owner or a founder.

## Close these before a pilot

### The product does not finish the job yet

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-05 | **Answers miss the 90% target without local embeddings on `t03` and on real tenders.** On 1 January 2027 ([ADR-0100](adr/ADR-0100-gated-hybrid-question-matching-and-degraded-scan-ocr-verification.md), [ADR-0101](adr/ADR-0101-bounded-clause-vector-cache-and-unified-doc-kind-gating.md)), zero-model rules score `77/81` (`95.1%`, `t01` `27/27`, `t02` `28/28`, `t03` `22/26` = `84.6%`, `0` wrong-clause, exit 1). With the cached gate-protected `bge-m3-q8_0.gguf` fallback (`--embed-url`), all 5 alternating A/B pairs pass (`79/81` = `97.5%`, `t03` `24/26` = `92.3%`, `answers_95ci=[91.4%, 99.3%]`, `23/23` decoys, `0` CWM, exit 0; `calls` `60 → 25`, `texts` `460 → 147`, `3.54×` faster median under shared host load; cached 60-decoy check `57/60`, `calls=41 texts=125`, `0` new leaks). On two external open-access World Bank tenders (EN/FR, outside git; prior 31 December 2026 zero-model run, not re-run with `bge-m3`), rules score `27/32` (`84.4%`) answers and `32/33` (`97.0%`) mandatory recall (`r01` EN `13/16`, `r02` FR `14/16`, `8/8` decoys, `0` CWM), exiting 1 | `cargo run -p kotev-eval -- --set full` (exit 1), `--embed-url` (exit 0), and external `--golden` run (exit 1) ([results](../eval/README.md)) | Engineering | At least 90% in the blind test on unseen real client tenders (G-06) |
| G-06 | **No real tender has been tried.** The three test tenders are synthetic and have one author. The specification asks for 10 or more real ones, some scanned and some lost | [Model card](MODEL_CARD.md#evaluation-data) | Owner | 10 real tenders with reference lists are in a protected folder, and the evaluation has run on them |

### Nobody can install it yet

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-07 | **No production release exists.** Both Windows (`.exe`, `.msi`) and Debian (`.deb`) release and trial pipelines are wired: `trial-build.yml` walks clean-container `.deb` install, `scripts/verify-deb.sh`, packaged worker smoke tests, Linux CycloneDX 1.7 SBOMs + AIBOM, and ephemeral Cosign v3 offline sign/verify ([ADR-0087](adr/ADR-0087-a-trial-build-walks-the-path-of-a-release-before-anybody-pushes-a-tag.md)). The `release` environment and its signing keys do not exist, so `release.yml` has never run | GitHub shows 0 environments and 0 secrets | Owner, then Engineering | A tag builds the installers, and a person checks them with [How to verify a release](runbooks/verify-a-release.md) |
| G-08 | **No run of the window on Windows is on record.** CI tests the core there, not the window. The folder dialog, printing, notifications, the scheduled reminder and an update are unproven | [README](../README.md#status) | Engineering, with a Windows PC | One person installs the app on a clean Windows PC and takes a tender from setup to a saved bid pack that opens in Word |
| G-09 | **The installer holds no local AI.** The build leaves out `llama-server` and the model files. Without them the app searches past bids by words only, and sorts requirements by rules. A person has to place the files by hand | `.github/workflows/release-build.yml` bundles only the worker. `apps/desktop/src-tauri/src/mode_a.rs` looks for the server beside the app | Owner decides, Engineering builds | The pilot agreement says that local AI is absent, or a signed pack installs it |

### Decisions and reviews that only people can give

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-11 | **No review of the security design by a person is on record.** An AI agent made most recorded decisions, key handling and recovery included | The "Decided by" column of the [decision records](adr/README.md) | Owner | A security engineer has reviewed key handling, recovery and the event fold |
| G-12 | **The pilot country and the retention period are open.** They fix the data protection law and when a tender is destroyed. The 90 days in the code is a placeholder, and the app now deletes by it. A close fixes the date of a tender | [Security specification](security/security-specification.md#open-items), items 1 and 2 | Owner, with counsel | Both are decided and written in the specification |
| G-13 | **There is no address for vulnerability reports.** The response times and the support period are not set either | [`SECURITY.md`](../SECURITY.md), [disclosure policy](security/disclosure-policy.md) | Owner | The three values are set and the policy is published |

## Close these before general sale

| ID | Gap | How we know | Who | Closed when |
|---|---|---|---|---|
| G-14 | **No outside security test.** The target is OWASP ASVS 5.0.0 Level 2, and nobody has assessed it. The `hpke` and `vsss-rs` crates state no paid audit | [Security specification](security/security-specification.md#standards) | Owner | An outside firm has tested the app and the hosted API, and its serious findings are fixed |
| G-15 | **Windows will warn about the publisher.** There is no Authenticode certificate | [How to publish a release](runbooks/publish-a-release.md) | Owner | The installers carry the signature |
| G-16 | **No terms.** The repository has no customer licence agreement. The installer carries the notices of the open-source parts ([ADR-0089](adr/ADR-0089-the-installer-carries-the-notices-of-everything-from-outside.md)), and counsel has reviewed neither them, nor the LGPL libraries of the PDF reader, nor the licence CDLA-Permissive-2.0 of the model that reads tables | No such file exists outside the test fixtures | Owner with counsel | The installer shows the terms, and counsel has confirmed the notices |
| G-17 | **Counsel has not answered** how Article 50 of the EU AI Act and the EU Cyber Resilience Act apply | [Model card](MODEL_CARD.md), [disclosure policy](security/disclosure-policy.md) | Owner with counsel | The answers are recorded |
| G-18 | **No second person approves a change to `main`.** Since 29 December 2026 a merge or a push needs the nine CI jobs to pass, for administrators too, and nobody can force-push or delete the branch | The protection of `main` on GitHub names the nine jobs and requires no approval. [`CODEOWNERS`](../CODEOWNERS) names two accounts | Owner | `main` also requires a review by a second person |
| G-19 | **One laptop of three is measured.** The 16 GB laptop wrote 5.43 tokens a second, below the estimate of 8 to 15. The 8 GB and 32 GB laptops are not measured | [AI risk manifest](../governance/ai_risk_manifest.yaml) | Engineering, with the laptops | All three are measured, and each supported size has a pinned model or a statement that it has none |
| G-22 | **Accessibility is checked by tools only.** No test with a screen reader, in the Windows web view, or with text at 200% in the current layout is on record | [ADR-0059](adr/ADR-0059-the-window-reads-a-time-in-its-own-zone-asks-before-an-act-it-cannot-take-back-and-asks-the-core-before-every-screen.md) | Engineering | A person has finished the main tasks with NVDA on Windows, in English and in French |
| G-25 | **Nobody is named to read the nightly report.** The mutation tests and the fuzzing run each night, and open an issue when they find something ([ADR-0088](adr/ADR-0088-the-slow-tests-run-every-night-and-their-findings-open-an-issue.md)). Batch 4a (`24bd056e`, `nightly.yml` `53261391835` `15/15` green) burned down `scripts/mutants-accepted.txt` from `222` to `87` (`kotev-readiness` `14 -> 0`, 10 `kotev-domain` modules `123 -> 2` provably equivalent: `KeyRing::raise_package` `> -> >=` and `explain_change` `< -> <=`). Batch 4b (`2027-01-02`) burned down `state.rs` `27 -> 0`, leaving `60` entries (`58` in `fold.rs` queued for Batch 4c + `2` equivalent) | `scripts/mutants-accepted.txt` (`60` entries: `58` remaining + `2` equivalent) | Owner names the person, engineering writes the tests | A named person gets the issue, and only provably equivalent mutants remain |
| G-26 | **One accepted vulnerability lacks approval.** The founders have not approved the statement on `pillow` | [VEX statements](security/vex/README.md) | Owner | Both founders have approved it |

## Left out on purpose

- **macOS.** Its key store has been type-checked and never run. The release workflow builds no installer
  for it.
- **Online drafting (Mode B).** Standard builds leave it out. It needs counsel's opinion for each country
  and a provider that keeps nothing. Its redaction does not find names.
- **Revoking a licence.** A licence works until its last day
  ([ADR-0063](adr/ADR-0063-a-release-can-be-licensed-updated-and-diagnosed.md)).
- **The limits of the event fold and the shared folder** are in
  [Know what is still open](architecture/traceability.md#know-what-is-still-open).

## What passed

On `24bd056e` (`landwind22/KotevIQ#41`, mirrored identically to `mpairwe7/kotevIQ`, verified `2027-01-02`), **9/9 active CI checks passed** across Linux and Windows (`ci/coverage` `53s`, `ci/linux-shell` `18m5s`, `ci/read-pdfs` Ubuntu `6m1s` & Windows `7m43s`, `ci/requirements-report` `7s`, `ci/static-analysis` `26s`, `ci/supply-chain` `33s`, `ci/verify` Ubuntu `31m53s` [rerun passed after a 1.9 ms transient flake in untouched `kotev-store::local::search_reopened_vector_index_answers_the_first_query_under_one_second`] & Windows `37m55s`; `trial-build` did not trigger as no packaging path changed), and **`nightly.yml` (`53261391835`) passed 15/15 jobs** (10 mutation shards, 4 fuzz targets, and `check-mutants.mjs`). On prior `192d7119` (`landwind22/KotevIQ#38`), `read-pdfs` printed `stage4_ocr:` point metrics on both OSes (Ubuntu `2.57 s/page`, `clean_word_ret=1.000`, `photocopy_word_ret=1.000`, `critical_exact=6/6`, `ruled_hit=True`, `borderless_tokens=6/6`; Windows `2.48 s/page`, `clean_word_ret=0.946`, `photocopy_word_ret=1.000`, `critical_exact=6/6`, `ruled_hit=True`, `borderless_tokens=6/6`), so Stage 5 model swaps remain gated on `G-06` real client pilot tenders. The table below mixes that baseline with the earlier `72ffe8ed` / PR #32 checks noted per row; see the [standards and traceability ledger](architecture/standards-and-traceability.md) for the full metrics record.

| Check | Result |
|---|---|
| Requirements traceability (`scripts/requirements-report.mjs`, `feat/g25-mutation-burndown-state`) | `142` of `142` IDs covered (`1,395` tests naming an ID, `0` dangling `verified_by`) |
| Rust workspace (incl. hosted API, client & targeted `72ffe8ed` suites) | Full workspace passed in CI (`verify (ubuntu-24.04)` and `verify (windows-2025)`); local targeted suites: `kotev-store --lib` `18/18`, `analytics` `10/10`, `kotev-desktop --lib` `69/69`, `hosted_place` `9/9`, `index_forgets` `7/7`, `indexer_cpu` `1/1` (`13.0%–13.1%`), `suggestion_drafts` `33/33` |
| Interface (`pnpm --dir apps/desktop run check`, `b3a6780a` baseline) | `606/606` passed (`39/39` files; automated `axe` checks green) |
| Parsing worker (`ruff`, `mypy --strict`, `pytest`, PR #32) | `160 passed, 16 skipped` (`pii.py` `97%` coverage; the 2 new degraded-scan/table OCR tests in `worker/tests/test_docling.py` skip locally without Docling models and run in CI `read-pdfs`) |
| Live Podman + ngrok deployment (`72ffe8ed`) | Both images stamped `org.opencontainers.image.revision=72ffe8ed`; `/healthz` `200`, `/readyz` `200`, `/metrics` `403`, `/` `200`, unsigned `GET /v1/workpacks/test/index` `400`, gzip asset `200` on local and ngrok HTTPS |
| Accuracy evaluation (synthetic full set), 1 January 2027 | Zero-model rules **fail (exit 1)**: `77/81` (`95.1%`, `t03` `22/26` = `84.6%`); live gated `bge-m3` fallback **passes (exit 0, 5 alternating A/B pairs)**: `79/81` (`97.5%`, `t03` `24/26` = `92.3%`, `23/23` decoys, `0` CWM; cached `calls=25 texts=147` vs uncached `60/460`, `3.54×` faster median; cached 60-decoy check `57/60` with `calls=41 texts=125` and `0` new leaks). External World Bank EN/FR (zero-model, 31 Dec 2026) **fails (exit 1)** (G-05) |

Tests that pass do not show that a person can do the work. Two features had passing tests and no way to reach them in the
window (G-02 and ADR-0097, both closed). The requirements report counts a requirement as covered when a test names it, and
many of those tests call the core directly.

## The order that saves the most time

1. Build one installer and use it on Windows (G-07, G-08), and decide on local AI (G-09).
2. Collect real tenders (G-06), then work on accuracy (G-05).
3. Start the reviews and decisions now, beside this work (G-11 to G-13). They wait for people, not for
   code.

## Check the state again

```
gh run list --workflow release.yml
gh api repos/landwind22/KotevIQ/environments --jq .total_count
gh api repos/landwind22/KotevIQ/branches/main/protection
cargo run -p kotev-eval -- --set full
```

When a gap closes, delete its row in the pull request that closes it, and keep the other IDs as they are.
G-38 (the Authority decision trail did not move to a replacement Authority PC on handover) is closed by [ADR-0108](adr/ADR-0108-portable-authority-decision-trail-across-handover.md): on trusted handover (`App::hand_over_view`), the old Authority PC double-seals local `suggestion_decision` steps and previously received `transferred_decision` rows (without source file names, paths, or passages per `C-19`) under the tender's `KIQ2` content key and HPKE to the successor Authority PC, persists them in `decision_trail_outbox`, and delivers them over folder (`decision-trail-{device_id}-{tender_id}.json`) or hosted (`decisions/{device_id}-{written_at}.json`) transports; the successor verifies a spine-accepted `HandOver` and imports once into separate read-only tables (`Migration 0039`, purged on shred per `C-15`, never entering `Final Polish` per `C-09`). Un-released decisions on a lost or stolen Authority PC never leave it before handover. Verified by `verify_decision_trail_checks_slot_signature_size_and_domain_separation`, `migration_0039_creates_decision_trail_tables_and_cascades_on_tender_delete`, `g_38_transferred_decisions_and_outbox_round_trip_deduplicate_and_ignore_shredded`, `fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key`, `g_38_handing_over_the_authority_role_moves_rejected_taken_back_and_unreleased_decisions_to_the_new_pc`, `g_38_hosted_authority_handover_transfers_decision_trail_ciphertext_only`, `services/workpack-api/tests/client_contract.rs`, and `services/workpack-api/tests/ciphertext_only.rs`.
G-23 (a French window showed English prose sent by the core for alerts, scheduled alert subjects, win themes, missing mail subjects, readiness trend labels, deadline revisions, and pilot model notes) is closed by [ADR-0107](adr/ADR-0107-structured-alert-and-view-codes-for-french-i18n.md): Migration `0038` adds nullable `detail_json` to `in_app_alert` (preserving `dedupe_key`, decoding `NULL` as `AlertDetail::Legacy` marked `lang="en"`, and returning `Corrupt` on malformed JSON), all 20 `new_in_app_alert` call sites across 16 `in_app_alert` codes emit typed `AlertDetail` variants, and the remaining DTOs replace hardcoded English strings with tagged codes/options formatted in EN/FR (`APPROVED_PRIVACY_WORDING` and `DiagnosticLog` stay English intentionally); verified by `migration_0038_preserves_legacy_in_app_alerts_and_stores_detail_json`, `alert_detail_round_trips_all_structured_variants_and_falls_back_on_legacy`, `fr_17_search_mbox_returns_none_when_subject_is_missing_or_blank`, `apps/desktop/src/shared/in-app-alerts.test.tsx`, and EN/FR screen tests.
G-35 (Word/PDF/Office/image drafts were not quoted beside suggestions or in Change Trace) is closed by [ADR-0106](adr/ADR-0106-superseded-policy-detection-worker-draft-quoting-and-ocr-ci-metrics.md): `App::extract_draft_text` stages supported file drafts privately per workpack (on Unix: `0o700` dir, `0o600` `O_NOFOLLOW` file, opaque UUID filename, removed immediately on `Drop`, crash-orphaned files purged on startup), parses them through the local worker respecting RAM-tier arbitration, caches zeroized text in an epoch-guarded byte- and count-bounded LRU `DraftTextCache` purged on lock (`FR-74`) and shred (`C-15`), and feeds both `draft_texts` and `change_trace::Leads::passage`; verified by `uc_08_a_word_or_pdf_draft_is_quoted_via_the_worker_and_staged_files_are_removed` and `fr_74_and_c_15_draft_text_cache_enforces_epoch_byte_cap_and_lru_eviction`.
G-39 (Heritage Search did not mark superseded policy versions) is closed by [ADR-0106](adr/ADR-0106-superseded-policy-detection-worker-draft-quoting-and-ocr-ci-metrics.md): `kotev_heritage::superseded_policy_files` compares same-ownership normalized EN/FR policy filenames (cross-folder for `Ownership::Ours`; folder-scoped for `NotOurs`, `Unknown`, and bare one-word titles via opaque `parent_hash` per `C-19`; guarding EPC standards edition numbers like `ISO 9001-2015`, `ASME B16.5-2020`, and `ISO/IEC 27001-2022`, identical `content_hash` copies, and indeterminate same-year dates), and `reuse::judge` surfaces `"superseded_policy"` in EN/FR; verified by `fr_13_superseded_policy_files_marks_older_dated_versioned_and_french_policies`, `fr_13_heritage_search_marks_older_policy_version_as_superseded`, and `HeritageHitRow` EN/FR `axe` tests.
G-40 (Reference Library v1 and newer-library notification) is closed: `reference-library/v1/` curates six verbatim open-licensed official EN/FR sources (UK Procurement Act 2023, EU Directive 2014/24/EU EN & FR, US OSHA 29 CFR 1926 Subpart C, US FAR Part 14 Subpart 14.2, and Nigeria Public Procurement Act 2007), recorded in `governance/ai_risk_manifest.yaml` and verified with `kotev-licence library --notice-out` and `verify-library`; signed `LibraryNotice` bundles announce newer libraries via HTTPS (no org/tender/device headers), a bundled file, or a shared-folder notice file without syncing libraries or bypassing vendor verification.
G-36 (hosted Bid Manager reminders, standby delivery, and offered passages) is closed: hosted Work Packs carry signed immutable `Offers`, `AlertAddress`, `StandbyPc`, `StandbyDelivery` (with Authority-only `DELETE` on clear), and tender-sealed `ReminderAttempts` objects (`kotev-crypto::team_objects`), with strict caller-signer binding on `PUT` and Work Pack membership checks on standby targets; verified by `services/workpack-api/tests/{client_contract,ciphertext_only}.rs` and isolated per-PC tests in `apps/desktop/src-tauri/tests/hosted_place.rs`.
G-37 (requirements were read in English only) is closed: `crates/kotev-sectionalizer` now extracts French obligations, disqualifications, checklists (distinguishing French `"O"` = *Obligatoire* from English `"O"` = *Optional*), addendum instructions and five-department routing, verified by `crates/kotev-sectionalizer/tests/french.rs` and an external World Bank French tender (`r02-wb-travaux-fr`, `0/16` → `15/16` mandatory recall, `4/16` → `14/16` answers).
G-10 (GitHub started no CI job) is closed: the account runs jobs again since 27 December 2026.
G-24 (there was no user guide) is closed by the [user guide](user-guide.md). Writing it showed that a Department Lead could
not choose the folders of past bids, which
[ADR-0097](adr/ADR-0097-each-key-holder-chooses-the-folders-of-past-bids-where-they-work.md) closes too.
G-29 (a search by meaning was slow in a very large archive) is closed by
[ADR-0095](adr/ADR-0095-a-short-code-chooses-which-passages-a-search-by-meaning-compares.md),
G-21 (a folder of past bids could not leave the list) and G-33 (the index kept the old text of a file that can no longer be
read) are closed by [ADR-0084](adr/ADR-0084-the-index-holds-only-what-the-allowed-files-show-now.md),
G-20 (the hosted Work Pack had no operations guide) is closed by
[ADR-0090](adr/ADR-0090-the-hosted-work-pack-comes-back-whole-from-a-backup-and-refuses-work-it-cannot-finish.md),
G-34 (a suggestion could be saved without its audit entry) is closed by
[ADR-0075](adr/ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md),
G-31 (every file was labelled "Ours") by
[ADR-0071](adr/ADR-0071-the-authority-enters-the-names-of-the-organisation-and-a-file-that-holds-none-of-them-is-no-proof.md),
G-02 (Final Polish was always empty) is closed by
[ADR-0070](adr/ADR-0070-final-polish-drafts-one-suggestion-at-a-time-from-the-authoritys-own-files.md),
G-28 (four acts had no screen) by
[ADR-0069](adr/ADR-0069-the-people-who-run-the-bid-steer-its-open-work-from-the-screens-that-show-it.md),
G-27 (a released bid could not be corrected) by
[ADR-0068](adr/ADR-0068-each-owner-answers-a-release-and-one-section-sent-back-opens-the-bid-again.md),
G-04 (no PDF had been read) by
[ADR-0067](adr/ADR-0067-the-worker-carries-the-models-that-read-a-pdf-and-downloads-none.md),
G-03 (a closed tender was never deleted) by
[ADR-0066](adr/ADR-0066-the-authoritys-pc-asks-for-a-due-deletion-by-itself-after-a-week-of-warning.md), and
G-01 (the finished bid could not leave the app) by
[ADR-0065](adr/ADR-0065-a-release-is-one-bid-pack-that-the-authority-saves-and-a-file-section-travels-whole.md).
