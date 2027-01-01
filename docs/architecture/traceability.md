# Traceability

This page shows how to get from a question about KotevIQ to the evidence that answers it: from a
requirement, a decision, a threat or an operation to the code and the test. It also lists the
limits that are admitted and still open. It describes the tree on 2027-01-01 (`72ffe8ed`). For the
dated live-verified standards ledger and PR #30 metrics snapshot, see
[Standards, compliance and traceability ledger](standards-and-traceability.md).

## Follow one of five chains

| Start from | Follow | It ends at | What keeps it true |
|---|---|---|---|
| A requirement ID, such as `FR-41`, `C-12` or `UC-13` | The tests whose names start with the ID. Run `node scripts/requirements-report.mjs` (`142` of `142` IDs covered across `1,355` tests) | The tests, and the IDs with no test yet | The CI job `requirements-report` fails when a test names an ID the specification lacks |
| A decision | The record in the [decision index](../adr/README.md), then its Confirmation section | The tests and gates that hold the decision | A reviewer. A record is never edited, so a test it names may since have been renamed. This page, the threat model and the pages below carry the current names |
| A threat | Its row in the [threat model](threat-model.md) | The control, the decision and the tests | `scripts/check-doc-pointers.mjs` |
| An operation | Its diagram in [sequences](sequences.md) or [flows](flows.md) | The code, the decisions, the tests and the runbook | `scripts/check-doc-pointers.mjs` |
| An AI risk | Its entry in `governance/ai_risk_manifest.yaml`, then `verified_by` | The tests | The CI job `requirements-report` fails when a `verified_by` entry names no test |

A test name carries the rule it proves. `fr_41_blocks_go_when_gate_unmet` proves FR-41,
`adr_0045_a_second_app_on_one_data_folder_is_refused_until_the_first_closes` holds ADR-0045, and
a name that starts with `b1_`, `k1_` or `r44_` answers a finding of an independent review, which
the record of the fix names.

## Find a subject

Each row gives the records to read in order, where the code is and where its tests are.

| Subject | Decisions | Code | Tests |
|---|---|---|---|
| Layers and the network rule | ADR-0003, ADR-0005 | `scripts/check-boundaries.mjs` | `scripts/check-boundaries.test.mjs` |
| Window capabilities | ADR-0036, ADR-0039 | `scripts/check-capabilities.mjs`, `apps/desktop/src-tauri/permissions/windows.toml` | `scripts/check-capabilities.test.mjs` |
| Tender rules | ADR-0004, ADR-0006, ADR-0007, ADR-0009, ADR-0025 | `crates/kotev-domain/src/state.rs`, `crates/kotev-readiness` | `crates/kotev-domain/tests/tender_rules.rs` |
| The event fold | ADR-0004, ADR-0024, ADR-0032, ADR-0033, ADR-0041, ADR-0044, ADR-0048 | `crates/kotev-domain/src/fold.rs` | `crates/kotev-domain/tests/fold_scenarios.rs`, `crates/kotev-domain/tests/fold_invariants.rs`, `crates/kotev-domain/tests/fold_properties.rs` |
| Names | ADR-0030 | `crates/kotev-crypto/src/names.rs` | `crates/kotev-app/tests/service.rs` |
| Keys and grants | ADR-0013, ADR-0044, ADR-0048, ADR-0051, ADR-0053, ADR-0055, ADR-0058 | `crates/kotev-sync/src/round.rs`, `crates/kotev-crypto/src/grant.rs`, `crates/kotev-crypto/src/object.rs` | `crates/kotev-sync/tests/key_management.rs`, `crates/kotev-sync/tests/review_44.rs`, `crates/kotev-sync/tests/review_53.rs` |
| Devices and enrolment | ADR-0015, ADR-0016, ADR-0039 | `crates/kotev-sync/src/directory.rs`, `crates/kotev-crypto/src/directory.rs`, `apps/desktop/src-tauri/src/enrolment.rs` | `apps/desktop/src-tauri/tests/enrolment.rs`, `crates/kotev-sync/tests/key_management.rs` |
| Sync and folder repair | ADR-0042, ADR-0045, ADR-0048, ADR-0054 | `crates/kotev-sync/src/round.rs`, `crates/kotev-sync/src/folder.rs` | `crates/kotev-sync/tests/sync.rs`, `crates/kotev-sync/tests/repair.rs`, `crates/kotev-sync/tests/review_54.rs`, `apps/desktop/src-tauri/tests/work_pack_folder.rs`, `apps/desktop/src-tauri/tests/review_54.rs` |
| Succession: hand-over, take-over, re-anchor | ADR-0031, ADR-0034, ADR-0041, ADR-0043, ADR-0044, ADR-0047, ADR-0048, ADR-0049, ADR-0053 | `crates/kotev-domain/src/fold.rs`, `crates/kotev-sync/src/round.rs`, `crates/kotev-app/src/service.rs`, `apps/desktop/src-tauri/src/app.rs` | `crates/kotev-sync/tests/succession.rs`, `apps/desktop/src-tauri/tests/succession.rs`, `crates/kotev-domain/tests/review_41.rs`, `crates/kotev-sync/tests/review_53.rs` |
| The release and the owners' answers | ADR-0065, ADR-0068 | `apps/desktop/src-tauri/src/bid_pack.rs`, `apps/desktop/src-tauri/src/release_review.rs` | `apps/desktop/src-tauri/tests/bid_pack.rs`, `apps/desktop/src-tauri/tests/release_review.rs` |
| Moved requirements, milestones and missing items | ADR-0069 | `apps/desktop/src-tauri/src/bid_control.rs`, `crates/kotev-domain/src/state.rs` | `apps/desktop/src-tauri/tests/bid_control.rs`, `crates/kotev-domain/tests/tender_rules.rs` |
| Whose document a file is | ADR-0071 | `crates/kotev-domain/src/names.rs`, `crates/kotev-heritage/src/ranking.rs`, `apps/desktop/src-tauri/src/organisation_names.rs`, `apps/desktop/src-tauri/src/passages.rs` | `apps/desktop/src-tauri/tests/organisation_names.rs`, `apps/desktop/src-tauri/tests/suggestion_drafts.rs` |
| Final Polish suggestions | ADR-0025, ADR-0070 | `crates/kotev-polish/src/pipeline.rs`, `crates/kotev-polish/src/verify.rs`, `apps/desktop/src-tauri/src/polish_drafts.rs` | `crates/kotev-polish/tests/pipeline.rs`, `crates/kotev-polish/tests/verify.rs`, `apps/desktop/src-tauri/tests/suggestion_drafts.rs` |
| The trace of changes at the Final Authority Gate | ADR-0075 | `apps/desktop/src-tauri/src/change_trace.rs`, `crates/kotev-store/src/suggestions.rs`, `apps/desktop/src/shared/change-trace.tsx` | `apps/desktop/src-tauri/tests/change_trace.rs`, `apps/desktop/src/features/final-polish/change-trace.test.tsx` |
| Flags on the AI's work | ADR-0076 | `crates/kotev-domain/src/state.rs`, `apps/desktop/src-tauri/src/doubts.rs`, `apps/desktop/src/shared/doubts.tsx`, `apps/desktop/src/features/readiness/DoubtsPanel.tsx` | `crates/kotev-domain/tests/tender_rules.rs`, `apps/desktop/src-tauri/tests/doubts.rs`, `apps/desktop/src/features/readiness/doubts.test.tsx` |
| Passages that the Bid Manager offers | ADR-0078 | `apps/desktop/src-tauri/src/offers.rs`, `crates/kotev-store/src/offers.rs`, `apps/desktop/src/shared/offers.tsx`, `apps/desktop/src/features/operations/OfferPassage.tsx` | `apps/desktop/src-tauri/tests/offers.rs`, `apps/desktop/src-tauri/tests/suggestion_drafts.rs`, `apps/desktop/src/features/operations/offers.test.tsx` |
| Deletion | ADR-0034, ADR-0035, ADR-0044, ADR-0066 | `crates/kotev-domain/src/fold.rs`, `crates/kotev-app/src/service.rs`, `apps/desktop/src-tauri/src/retention.rs` | `apps/desktop/src-tauri/tests/shred.rs`, `apps/desktop/src-tauri/tests/thief.rs` |
| The hosted Work Pack & Sia storage | ADR-0014, ADR-0046, ADR-0050, ADR-0056, ADR-0058 | `services/workpack-api/src`, `services/workpack-api/src/sia_s3d.rs` | `services/workpack-api/tests`, `services/workpack-api/tests/sia_s3d.rs` |
| The local store | ADR-0029, ADR-0042, ADR-0058, ADR-0095, ADR-0099 | `crates/kotev-store`, `crates/kotev-store/src/index.rs`, `crates/kotev-store/src/pilot.rs`, [data model](data-model.md) | `crates/kotev-store/tests`, `crates/kotev-store/tests/pilot.rs`, `crates/kotev-store/tests/local.rs` |
| Local secrets, disk encryption & app lock | ADR-0020, ADR-0036, ADR-0045, ADR-0047, ADR-0058 | `apps/desktop/src-tauri/src/secrets.rs`, `apps/desktop/src-tauri/src/disk_encryption.rs`, `apps/desktop/src-tauri/src/app_lock.rs`, `apps/desktop/src-tauri/src/app.rs` | `apps/desktop/src-tauri/tests/startup.rs`, `apps/desktop/src-tauri/tests/one_process.rs`, `apps/desktop/src-tauri/tests/secret_service.rs`, `apps/desktop/src-tauri/tests/pilot_vertical_slice.rs` |
| The window, operations, Heritage indexer & telemetry | ADR-0023, ADR-0037, ADR-0038, ADR-0040, ADR-0058, ADR-0093, ADR-0094, ADR-0099 | `apps/desktop/src-tauri/src/shell.rs`, `apps/desktop/src-tauri/src/views.rs`, `apps/desktop/src-tauri/src/operations.rs`, `apps/desktop/src-tauri/src/indexer.rs`, `apps/desktop/src-tauri/src/analytics.rs`, `apps/desktop/src` | `apps/desktop/src-tauri/tests/contract.rs`, `apps/desktop/src-tauri/tests/indexer_cpu.rs`, `apps/desktop/src-tauri/tests/pilot_vertical_slice.rs`, `apps/desktop/src/features/operations/operations.test.tsx` |
| Parsing worker, PDF OCR & PII redaction | ADR-0067, ADR-0099, ADR-0100 | `worker/main.py`, `worker/kotev_worker/docling_backend.py`, `worker/kotev_worker/pii.py` | `worker/tests/test_pii.py`, `worker/tests/test_docling.py`, `worker/tests/pdf_samples.py` |
| Sectionalizer (EN/FR) | ADR-0061, ADR-0099, ADR-0100 | `crates/kotev-sectionalizer/src/matching.rs`, `crates/kotev-sectionalizer/src/vocabulary.rs`, `crates/kotev-sectionalizer/src/interrogate.rs` | `crates/kotev-sectionalizer/tests/french.rs`, `crates/kotev-sectionalizer/tests/own_words.rs`, `crates/kotev-sectionalizer/tests/interrogate.rs` |
| Mailbox search | FR-17 | `apps/desktop/src-tauri/src/gaps.rs`, `apps/desktop/src-tauri/src/pst.rs` | `apps/desktop/src-tauri/tests/remaining_ids.rs` |
| Reminders | ADR-0028, ADR-0029, ADR-0047, ADR-0058 | `apps/desktop/src-tauri/src/reminders.rs`, `crates/kotev-deadline`, `crates/kotev-notify` | `apps/desktop/src-tauri/tests/reminders.rs` |
| Clocks and alerts | ADR-0042, ADR-0048, ADR-0049 | `crates/kotev-app/src/service.rs`, `apps/desktop/src-tauri/src/app.rs` | `apps/desktop/src-tauri/tests/clock.rs` |
| Models, AIBOM and Mode B | ADR-0011, ADR-0019, ADR-0025, ADR-0028, ADR-0057, ADR-0058 | `crates/kotev-ai`, `scripts/export-aibom.mjs`, [model card](../MODEL_CARD.md) | `crates/kotev-ai/tests`, `scripts/export-aibom.test.mjs` |
| Supply chain and releases | ADR-0010, ADR-0017, ADR-0021, ADR-0026, ADR-0058 | `.github/workflows`, `worker/kotev-worker.spec`, [how to verify a release](../runbooks/verify-a-release.md) | The CI jobs `supply-chain` and `static-analysis` |
| Documentation | ADR-0001, ADR-0027, ADR-0052 | `scripts/check-doc-pointers.mjs` | `scripts/check-doc-pointers.test.mjs` |

Every record is in the [decision index](../adr/README.md) under its number.

## See which record changed which

A record is never edited. A later record changes it, and the index notes the change in the status
of the earlier one. Each arrow below is one such note, from the earlier record to the later one.

```mermaid
flowchart LR
    a07["0007 rules in types"] --> a25["0025 second review"]
    a08["0008 founder defaults"] --> a22["0022 defaults adopted"]
    a14["0014 hosted API"] --> a46["0046 hosted grant rule"]
    a16["0016 directory in the Work Pack"] --> a46
    a20["0020 local secrets"] --> a36["0036 Linux"]
    a23["0023 desktop root"] --> a36
    a36 --> a40["0040 Linux package"]
    a24["0024 fold hardening"] --> a30["0030 names by hash"]
    a24 --> a32["0032 the spine"]
    a34["0034 recovery key attests"] --> a41["0041 cut back, re-anchor"]
    a35["0035 retention count"] --> a44["0044 creator confirms,<br/>named removals"]
    a37["0037 interface design"] --> a38["0038 the core's verdict"]
    a41 --> a44
    a42["0042 sync and repair"] --> a45["0045 one process"]
    a42 --> a46
    a42 --> a48["0048 key commitments,<br/>team-PC proposal"]
    a44 --> a47["0047 the app's ceremonies"]
    a44 --> a48
    a45 --> a47
    a46 --> a48
    a46 --> a50["0050 hosted set-aside"]
    a47 --> a49["0049 code read aloud"]
    a48 --> a49
    a48 --> a50
    a48 --> a51["0051 finding the creation"]
    a44 --> a53["0053 contested epochs"]
    a46 --> a53
    a48 --> a53
```

To read about a subject, start at the leftmost record in its chain and follow the arrows. The
last record holds the rule in force.

## Know what is still open

These limits are admitted in a record and no code closes them yet.

| Limit | Recorded in |
|---|---|
| A cut back also removes an honest Authority device that the thief handed the role to | ADR-0044, as H1 |
| Until every team PC re-pins, a re-pinned PC and one not yet re-pinned exchange the directory file on each sync | ADR-0048 |
| A clock hours ahead goes unnoticed on a tender whose writers write further apart than that | ADR-0048 |
| A tender whose creating PC is gone, or ever held the sequencer role in it, is deleted after retention only with two shares. A tender that the Authority's own PC created is one | ADR-0044 |
| A stolen Authority PC cannot change the recovery kit, because a directory changes the recovery key only when the current kit attests the change | ADR-0034 |
| Whoever holds two sheets of an old recovery kit and an older copy of the Work Pack can still open what that copy holds | ADR-0085 |
| On the hosted Work Pack, a thief holding the Authority's PC can take out the recovery grants until the operator removes that PC from the registry | ADR-0085 |
| On the hosted Work Pack, a creating PC that uploads its creation sealed under a key of its own making leaves the tender unreadable on every other PC | ADR-0050 |
| On the hosted Work Pack a team PC cannot grant a later key to a new Authority PC, which gets it from the recovery slot alone | ADR-0053 |
| After the thief hands the role to a PC it listed, the take-over must keep the event before the fork | ADR-0053 |
| After a take-over that keeps the event before the fork, the new Authority PC does not count the team's later work when a team PC wrote under the cut epoch before it synced the take-over, or when the new PC took the thief's key while the honest rotation was missing | ADR-0053 |
| No PC can set aside a file larger than any object, so it is refused on each pull until someone removes it. In place of a key grant, it keeps that key from the PC that the grant is for | ADR-0051, ADR-0054 |
| A folder that holds a file this PC cannot read is pulled on every sync | ADR-0047 |
| An entry of the wrong kind that the operating system does not let a PC rename stays until someone removes it. At an event or a section file it stops that PC's push. At a key grant the PC that the grant is for goes without that key | ADR-0054 |
| A kind folder that the operating system refuses to a PC stops that PC's pull of the Work Pack until someone opens or removes it. The PC reports it on every pass | ADR-0054 |
| An event that a PC cannot upload holds back that PC's later events, those of other tenders included | ADR-0054 |
| A PC that holds no tender and whose directory file is deleted from the folder does not see a new tender until the folder changes again or the app starts again | ADR-0047 |
| The macOS Keychain secret store is type-checked and has not yet run on macOS CI; Windows DPAPI roundtrip now runs on `verify (windows-2025)` | ADR-0023, ADR-0047, ADR-0058 |

The [README](../../README.md#status) says what works today and what does not, in full.

## Keep this page true

`scripts/check-doc-pointers.mjs` runs in `scripts/verify.sh`, so it runs in CI. It reads every
Markdown page except the decision records, the fold contract and the changelog, and it fails when:

- a link points to a file that the repository does not hold;
- a path in code font under `apps/`, `crates/`, `services/`, `scripts/`, `docs/`, `eval/`,
  `worker/`, `governance/` or `.github/` does not exist;
- a name in code font of four or more words joined by underscores, which is how tests are named,
  is not a word of any source file.

So a test that is renamed or deleted fails the gate until every page that names it follows. The
check does not read the diagrams and cannot tell whether a sentence is true. When you change a
flow, change its diagram in the same pull request
([ADR-0052](../adr/ADR-0052-describe-the-architecture-in-five-pages-with-diagrams-and-check-every-pointer-in-the-gate.md)).
