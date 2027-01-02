# Local store data model

This page describes the local store that `crates/kotev-store` implements: the file, its
tables, the triggers that guard them, and where the schema differs from the DDL in the
specification (section "Physical schema"). The schema itself is in
`crates/kotev-store/migrations/`.

## The file

Each OS user on each PC has one store file. It is a SQLCipher 4.20 database (SQLite 3.54.1),
built through `rusqlite` 0.44 with the `bundled-sqlcipher-vendored-openssl` feature.

| Setting | Value | Why |
|---|---|---|
| Key | 32 raw bytes, passed as `PRAGMA key = "x'<64 hex>'"` | The caller holds key material, not a passphrase, so no key derivation runs. The hex text lives in a buffer that is wiped on drop. |
| First open in a process | Waits until a throwaway in-memory connection accepts a key, once per process, for at most about a second | SQLite 3.54 marks itself initialised and only then runs SQLCipher's own initialisation, so a store keyed on another thread in that window was refused as "sqlcipher not initialized" (about 3% of runs that open stores on many threads at once). Proved by `stores_opened_on_many_threads_at_the_first_sqlite_use_in_a_process_all_open`. |
| Cipher check | `PRAGMA cipher_version` must return a version | A build without SQLCipher would write plaintext. `Store::open` refuses with `Denied`. |
| Wrong key | The first schema read fails | `Store::open` returns `Denied`, "the store key does not open the file". |
| `cipher_log_level` | `NONE` | SQLCipher otherwise writes failed page checks to stderr. |
| `foreign_keys` | `ON` | |
| `journal_mode` | `WAL` | |
| `secure_delete` | `ON`, checked | A deleted row is overwritten with zeros in its page. A shredded content key, or a row the purge deletes, would otherwise stay in the page's free space. `Store::open` refuses with `Denied` if the setting does not take. It does not reach the words in `chunk_fts`, which `tidy_word_index` merges away (ADR-0084). |
| `cache_size` | `-65536` (64 MiB) on the writer and the reader | A search by meaning in 200,000 passages reads 28 MiB of codes (ADR-0095). SQLCipher's default of 2 MiB would drop them while the same search still needs them. Proved by `search_p95_over_200_000_vector_chunks_stays_under_one_second`. |
| Extensions | sqlite-vec, registered on the store's own connection only | `vec.rs` holds the crate's only `unsafe` call. |

`Store::open_in_memory` gives the same schema in memory for tests. Nothing reaches a disk, so
nothing is encrypted.

The store keeps one writer connection (`conn`) behind a mutex and, for on-disk stores, a
separate read-only SQLCipher WAL connection (`read_conn`, `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`)
so analytical and read-model queries do not block behind writer commits. Every write runs in a
`BEGIN IMMEDIATE` transaction. `seal_connection`, `reopen_connection`, and `empty_the_log_quiesced`
acquire `conn` then `read_conn` in strict lock order so FR-74 RAM sealing and shred WAL truncation
stay atomic with zero reader races.

## Migrations

`PRAGMA user_version` holds the number of migrations applied. Migrations only move forward.
Each one runs in its own transaction together with its version bump, so a crash leaves the
file at a whole version. A file with a higher version than the app knows is refused with
`Invalid`.

| Version | File | Creates |
|---|---|---|
| 1 | `0001_work_pack.sql` | The event store, the outbox, the read models and their triggers |
| 2 | `0002_local.sql` | The audit log, suggestions, notifications, policy and the job queue |
| 3 | `0003_index.sql` | The keyword and vector index over the PC's own files |
| 4 | `0004_keys.sql` | The content-key vault and the pinned device directory |
| 5 | `0005_shred.sql` | The tombstones of shredded Work Packs and this PC's section files (ADR-0024) |
| 6–13 | `0006_...` to `0013_...` | Reminder claims, standby log, suggestions, section publish flags, and native 1,024-dim `bge-m3` vectors (ADR-0057) |
| 14 | `0014_pilot_wiring.sql` | Standby `reminder_log.device_id`, `success_log`, `in_app_alert`, `heritage_folder`, and `match_rating` (ADR-0058) |
| 15 | `0015_ga_hardening.sql` | `release_file`, `notification_address`, `local_licence`, `heritage_folder.folder_id`, and covering indexes |
| 16 | `0016_enterprise_analytics.sql` | Rebuilds `tender` (`outcome` adds `'no_bid'`); extends `success_log` (structured EPC win/loss fields and frozen milestone timestamps) and `suggestion` (`proposed_at`); adds `tender_readiness_snapshot`, `tender_analytics_stamp`, `evaluator_scorecard`, `eval_run_ledger`, `ai_telemetry_ring`, `audit_checkpoint`, `dept_roi_rollup`, and four covering analytical indexes |
| 17 | `0017_readiness_recompute.sql` | Marks the tenders whose readiness must be computed again |
| 18 | `0018_library_handover_pages.sql` | The installed library, Proven Set hand-overs and the pages of a tender document |
| 19 | `0019_signed_team_files.sql` | The signed status switch, and hand-overs keyed by holder and ID |
| 20 | `0020_bid_pack.sql` | `release_file` accepts a zip, the bid pack |
| 21 | `0021_suggestion_passages.sql` | `suggestion_source` keeps the name of the file and the passage that a suggestion was checked against (ADR-0070) |
| 22 | `0022_organisation_names.sql` | `organisation_names`, the newest names that the Authority signed; drops `source_file.ours`, which nothing wrote; adds `source_file.margins`, the words of the page headers and footers, and has every file read once more to fill it (ADR-0071) |
| 23 | `0023_one_due_date.sql` | Drops `missing_item.due_date`: every open item is due on the submission deadline of its tender (ADR-0073) |
| 24 | `0024_what_a_release_needs.sql` | `tender_readiness_snapshot` keeps the score without the mandatory gates and how many gates were open (ADR-0074) |
| 25 | `0025_why_a_suggestion_was_decided.sql` | `suggestion_decision`, each decision on a suggestion with who, when, why and the draft of the lead that counted (ADR-0075) |
| 26 | `0026_what_a_release_was_weak_in.sql` | `submission_quality`, what each release was weak in, and `tender_analytics_stamp` drops the score and the open gates of the day of the outcome (ADR-0077) |
| 27 | `0027_offered_passages.sql` | `offered_passages`, what a Bid Manager offers to the Authority, and `suggestion_source` keeps who offered a passage (ADR-0078) |
| 28 | `0028_how_a_requirement_counts.sql` | Drops trigger T-03; `readiness_line` takes the score 0.25, the new reasons, and whether the line is a gate and needs a document; both snapshot tables keep the number of the formula and six counts, and `tender_readiness_snapshot` also what moved the score (ADR-0082) |
| 29 | `0029_the_index_forgets.sql` | Deletes the text of files that are locked now, and writes the word index anew without the words of files that left it (ADR-0084) |
| 30 | `0030_what_the_recovery_kit_attested.sql` | Adds `attested_event`, the events that a recovery kit attested (ADR-0091) |
| 31 | `0031_what_a_search_warns_of.sql` | `reuse_allowed`, the flagged files that a person on this PC allowed to be used again; adds `organisation_names.clients`, the names of other clients; clears `source_file.privacy_flags`, which now keeps what the rules found in a file; adds `chunk.goes_on`, whether the next passage goes on with the same paragraph; adds `offered_passages.held`, the IDs of the offers that the Authority does not get, and `suggestion_source.content`, the hash that finds a source again after it was moved (ADR-0092) |
| 32 | `0032_the_library_is_searched.sql` | Drops `reference_library_source`; adds `library_source` and the word index `library_passage`, so a search can find the texts of the Reference Library (ADR-0093) |
| 33 | `0033_the_blind_test.sql` | Drops `evaluator_scorecard`; adds `blind_pack` and `blind_score`, the blind test of a released bid (ADR-0094) |
| 34 | `0034_a_short_code_finds_a_vector.sql` | Replaces `chunk_vec` with `chunk_vector` and `chunk_code`, and moves each vector (ADR-0095) |
| 35 | `crates/kotev-store/src/migrate.rs` (`reencode_chunk_codes`) | Re-encodes `chunk_code` rows in 1,024-row batches with deterministic Rademacher + 10-stage FWHT rotation (ADR-0099) |
| 36 | `0036_ocr_provenance.sql` | Adds OCR provenance columns on `chunk` and local `ocr_run` ledger (ADR-0103) |
| 37 | `0037_extraction_review_and_source_path.sql` | Adds composite-PK local `requirement_review` and `tender_source_path` tables (ADR-0104) |
| 38 | `0038_structured_in_app_alert_detail.sql` | Adds nullable `detail_json` on `in_app_alert` for typed localized alert rendering while preserving `dedupe_key` and `summary` for legacy rows (ADR-0107) |

A released migration is never edited. A schema change is a new file at the end of the list.
Nothing is released yet, so version 1 was edited once: `removed_key` became `removed_device`
when removal moved from keys to devices (ADR-0013).
The unit test `every_earlier_version_migrates_to_the_latest_schema` starts from every version
and checks that the result matches a fresh schema and keeps existing rows.

## Tables

### Event store

These two tables hold the local copy of each Work Pack's log. Every PC holds the same events.

| Table | Key | Holds |
|---|---|---|
| `sync_event` | unique (`workpack_id`, `event_id`) (`seq` gives arrival order) | Each `RecordedEvent` as JSON, plus `device_id` and `event_type` for queries. `event_id` is the event's SHA-256 name (ADR-0030). Immutable (T-01) until the purge on shred deletes it. |
| `outbox` | (`workpack_id`, `event_id`) (`seq` gives age) | Events written on this PC and not yet confirmed uploaded. `mark_uploaded` deletes the row. |

The `seq` column of `sync_event` is this PC's arrival order and nothing more: no rule reads it.
The fields the fold reads travel inside the event JSON and have no column of their own: the
statement's `own_prev`, `after`, `office`, `written_at` and `order`, and the bodies'
`TenderCreated.sequencer`, `HandOver.to`, `TakeOver.from` and `keep`, `KeyEpochRotated.removed`
and `ShredConfirmed.request` (see "The statement and the fold" below).

### Section files and shredded Work Packs

Migration 5 adds these two tables. Neither is a projection of the events.

| Table | Key | Holds |
|---|---|---|
| `section_file` | `version_id` (indexed by `workpack_id`) | This PC's copy of each section version: `sealed`, the bytes as they travel through the Work Pack, and `draft`, what they decrypt to. `Store` implements the `SectionFiles` port over it. The purge deletes these rows with the events, and `secure_delete` zeroes them. |
| `shredded_work_pack` | `workpack_id` | A tombstone: `workpack_id`, `tender_id` and `shredded_at`, and nothing of the tender's content. A Work Pack with a tombstone takes no event, key or section file again. No rowid. |

### Read models

These tables are rebuilt from the events. Each one is a projection of `TenderState`. Dropping
them and calling `WorkPackService::rebuild` restores the same rows.

| Table | Key | Projection of |
|---|---|---|
| `tender` | `tender_id` (unique `workpack_id`) | `Tender`, the confirmed deadline and `round_in_progress` |
| `removed_device` | `tender_id`, `device_id` | The keys of `removed_devices`, the cut-off map the fold settles from every rotation before it applies an event. The cut-off numbers are not stored. |
| `tender_document` | `doc_id` | `documents` |
| `deadline_change` | `change_id` | `deadline_changes` (C-18) |
| `section` | `section_id` | `sections` |
| `section_version` | `version_id` | `Section::versions` (C-07, C-08) |
| `requirement` | `req_id` | `requirements` |
| `requirement_share` | `req_id`, `section_id` | `Requirement::shared_with` |
| `evidence_link` | `req_id`, `ord` | `Requirement::evidence` |
| `missing_item` | `item_id` | `missing_items` (C-17) |
| `milestone` | `milestone_id` | `milestones` |
| `approval` | `approval_id` | `approvals` |
| `review_decision` | `approval_id`, `section_id` | `Approval::reviews` |
| `readiness_line` | `section_id`, `req_id` | The score lines of the readiness passed to the commit (FR-42) |

### Computed on this PC

| Table | Key | Holds |
|---|---|---|
| `readiness_snapshot` | `snapshot_id` | The readiness trend. A commit appends a row for a section only when its score, band or open gate count differs from that section's latest row. Sections with nothing to score are skipped. A rebuild does not recreate past rows, because they record when the score changed on this PC. |

### Local only

Nothing in these tables is synced.

| Table | Key | Holds |
|---|---|---|
| `audit_event` | `seq` | The hash-chained audit log (C-14). Append-only. |
| `suggestion`, `suggestion_source` | `suggestion_id`; `suggestion_id`, `source_ref`, `page` | Final Polish suggestions on the Authority's PC (C-09), each source with its file name, its passage, the hash of its content and, for a passage from the Bid Manager, who offered it |
| `suggestion_decision` | `decision_no` | Each decision on a suggestion as it was made: who, when, why, and which draft of the lead counted (ADR-0075). A decision that is taken back stays |
| `offered_passages` | `tender_id`, `device_id` | The passages that a Bid Manager's PC offers to the Authority, as one JSON list with the time it was written, the IDs of the offers that are held back and the Authority's PC that it was last written for (`FR-110`, ADR-0078, ADR-0092). They are on that PC and on the Authority's. A shred deletes them |
| `notification` | `notification_id`; unique `dedupe_key` | One reminder row per slot and generation: the deadline it was planned for, its status, and `claimed_at` exactly when it is being sent or `retry_at` exactly when it failed. No message text: the message is built from the tender at send time (C-12, ADR-0029) |
| `reminder_log` | `attempt_id`; unique (`notification_id`, `attempt_no`) | One row per send attempt: its time, the late flag, the route, standby `device_id`, and a provider reference or a fixed error text. Never the message or the address. The Authority PC and the named standby PC also publish those external attempts, signed, into the shared Work Pack folder |
| `staged_trigger` | `trigger_id` | The copies of a reminder placed outside the app. A tick records each ntfy sequence ID and calendar UID, and a moved deadline withdraws them (`e_02_a_staged_copy_is_recorded_and_withdrawn_when_the_row_is_cancelled`) |
| `external_send_log` | `send_id` | Mode B sends, with the excerpt hash only (C-13). `Store` implements `kotev_app::ports::ExternalSendLog` over this table (`crates/kotev-store/src/pilot.rs`) |
| `success_log` | `tender_id` | Closed tender outcomes with the reason for a loss, readiness basis points, debrief notes, baseline vs actual hours, and hours saved (`FR-50`, `FR-98`, `FR-109`, `UC-15`). It outlives the tender. The PC of the Bid Manager holds the outcome without the debrief and the hours |
| `submission_quality` | `tender_id` | What the last release of a tender was weak in, as counts for each department (`FR-108`, ADR-0077). It outlives the tender and holds no words of it. The PC of a lead holds only the own department |
| `in_app_alert` | `alert_id`; unique `dedupe_key` | In-app operational alerts (`N-01` to `N-20`) deduplicated per tender/event, with structured `detail_json` for EN/FR wording (ADR-0107; `NULL` decodes legacy `summary`) |
| `transferred_decision` | (`tender_id`, `from_device_id`, `suggestion_id`, `step_index`) | Read-only decisions received from a prior Authority PC on trusted handover (G-38, ADR-0108, Migration `0039`); excludes source file names/passages (`C-19`), never enters `suggestion` (`C-09`), and purges on shred (`C-15`) |
| `imported_decision_trail` | (`tender_id`, `signer_device_id`, `written_at`) | Tracks already-imported handover trails per sender so subsequent syncs and `change_trace` reads avoid redundant hosted fetches; purges on shred (`C-15`) |
| `decision_trail_outbox` | (`tender_id`, `recipient_id`, `written_at`) | Double-sealed handover decision trails awaiting upload to folder or hosted Work Pack; purges on shred (`C-15`) |
| `sent_decision_trail` | `tender_id` | Strictly monotonic non-negative `last_written_at` per tender across outbox clears; purges on shred (`C-15`) |
| `heritage_folder` | `folder_path` | Local read-only folder allow/exclude rules (`FR-10`, `UC-03`) — never leaves this PC |
| `match_rating` | `rating_id` | Pilot "useful & forgotten" department ratings (`FR-105`), purged per tender on shred after rolling numeric counts into `dept_roi_rollup` |
| `reuse_allowed` | `sha256` | The files with a privacy flag that a person on this PC allowed to be used again, by content, with the flags that they were told of (`FR-16`, ADR-0092). A wipe of the index deletes it |
| `library_source`, `library_passage` | `name`; none | The installed Reference Library (`FR-94`, ADR-0093): each source with its licence, rights, country, day of effect and whole text, and the passages of that text in an FTS5 table. A new library replaces every row. The index of past bids is in other tables, and a wipe of it leaves the library in place |
| `tender_readiness_snapshot` | `snapshot_id` | Per-tender persisted readiness trend snapshots appended when overall score, band, or open gates change |
| `tender_analytics_stamp` | `tender_id` | When the tender was GO for the first time (`first_go_at`) |
| `blind_pack` | (`tender_id`, `round`, `evaluator`) | What each of the two evaluators of a release got: the code of the sheet, which version comes first, the accepted difference, and the requirement IDs with their weights (`FR-100`, ADR-0094). It never leaves this PC and goes with the tender |
| `blind_score` | (`tender_id`, `round`, `evaluator`) | What an evaluator found, as numbers beside the title of the tender (`FR-100`, ADR-0094). It outlives the tender |
| `eval_run_ledger` | `run_id` | Persisted `kotev-eval` run summaries with provenance (`synthetic` vs `pilot`) and calibration metrics (Brier, ECE, macro-F1) |
| `ai_telemetry_ring` | `telemetry_id` | Bounded (2,000 rows) local SQLite inference/embedding telemetry ring buffer (zero prompts/prose; no OTLP exporter, `gen_ai.*` semantic-convention export unverified) |
| `audit_checkpoint` | `id` = 1 | Incremental `O(Δ)` audit chain verification checkpoint (`last_seq`, `last_hash`, `verified_at`) |
| `dept_roi_rollup` | (`quarter`, `department`) | Shred-surviving exact numeric quarterly ROI counters (`useful_forgotten`, `useful_known`, `not_useful`, `tender_count`); surfaced only when `tender_count >= 5` (cohort suppression; differential privacy unimplemented) |
| `org_policy` | `id` = 1 | The organisation policy as JSON, including the standby PC the Authority named |
| `organisation_names` | `id` = 1 | The newest names of the organisation and of other clients that this PC took in, with the PC that signed them and their number (ADR-0071, ADR-0092) |
| `section_publish` | `section_id` | The owner's publish choice per section (FR-86) |
| `content_key` | `workpack_id`, `epoch` | The 32-byte content key of each tender and key epoch this PC holds. `Store` implements `kotev_crypto::KeyVault` over it. No rowid, so a key is in one b-tree only. |
| `pinned_directory` | `id` = 1 | The one Authority key this PC trusts, the organisation ID, the highest directory serial accepted and that signed directory (ADR-0015, ADR-0016). `Store` implements `kotev_crypto::enrolment::PinStore` over it. |
| `job` | `job_id` | The resumable job queue |
| `source_file`, `chunk` | `file_id`; `chunk_rowid` | The PC's own files and their chunks. Paths stay here. A file read again with the same path and bytes keeps its `file_id`, because suggestions cite it. |
| `chunk_fts` | rowid = `chunk_rowid` | FTS5 over `chunk.text` and `chunk.heading_path`, external content |
| `chunk_vector` | `chunk_rowid` | The embedding of a passage: 1,024 little-endian `float32` (ADR-0057). A passage that was read while no model ran has none yet |
| `chunk_code` | `chunk_rowid` | 128-byte rotated binary short code: deterministic Rademacher sign flips + 10-stage Fast Walsh-Hadamard Transform sign bits. `vector_search` reads these first, then compares the full vectors of at least 500 candidates (`FEWEST_CANDIDATES = 500`, scaling upward with the requested hit limit) (ADR-0095, ADR-0099) |
| `match` | `match_id` | Requirement matches and their ratings |

## How a commit writes

`WorkPackStore::commit` runs these steps in one transaction. Any error rolls back all of them.

1. Set `defer_foreign_keys`, so foreign keys are checked once, at `COMMIT`.
2. Refuse new events for a Work Pack that has a tombstone, with `SHREDDED`.
3. Refuse an event whose `workpack_id` differs from the commit's, with `Invalid`.
4. Insert each event unless its (`workpack_id`, `event_id`) is held. A name is a hash that covers
   its Work Pack, so another Work Pack cannot hold it. A new event gets an outbox row when
   `upload` is true.
5. Bring the read models in line with `fold.state` and the readiness (see below).
6. Append a readiness snapshot for each section that changed.
7. Seal each audit entry after the current last record and append it.
8. If `fold.state` is shredded and no event of the Work Pack waits in the outbox, purge the
   Work Pack (see [Shredding a tender](#shredding-a-tender)).

After a commit that purged, the store empties its write-ahead log.

The projection compares the rows of the tender with the rows the state gives. It deletes rows
the state no longer has, updates rows that differ, and inserts new rows. Deletes run first and
inserts last, so a unique key that one row gives up is free before another row takes it. An
unchanged row is not written at all.

Two kinds of row are never updated in place: a `section_version` row, and a `requirement` row
that is already superseded. When one of them must change, the projection deletes it and
inserts the new row. That happens only when a late event makes the fold refuse an event it had
applied before. The late event may be one that sorts earlier, a rotation that cuts the author
off before that event, or an event with the same device and sequence number that another PC
has built on (ADR-0024). For example, the Authority imports a draft offline while a
section owner publishes offline. The import sorts first, so every PC refuses the publish, and
the PC that applied the publish must drop its version row.

`evidence_link` is written after `requirement`, which also restores the links of a superseded requirement that was deleted
and inserted again.

An identifier that another tender's rows already use makes the insert fail with `Conflict`.
A row never moves from one tender to another.

## Triggers

| ID | Name | Fires on | Does |
|---|---|---|---|
| T-01 | `t01_version_no_update` | `UPDATE` on `section_version` | Aborts. |
| T-01 | `t01_event_no_update` | `UPDATE` on `sync_event` | Aborts, except one change: `attested` from false to true with everything else equal, when the recovery key's attestation of a held event arrives (migration 0009, ADR-0033). |
| T-01 | `t01_event_no_delete` | `DELETE` on `sync_event` | Aborts unless the event's tender is shredded. |
| T-02 | `t02_audit_chain` | `INSERT` on `audit_event` | Aborts unless `seq` is the last `seq` plus 1 and `prev_hash` is the last row's `hash`. |
| C-07 | `c07_audit_no_update`, `c07_audit_no_delete` | `UPDATE` or `DELETE` on `audit_event` | Aborts. |
| T-04 | `t04_open_needs_deadline` | `UPDATE OF status` on `tender` | Aborts if the new status is `open` and `deadline_at`, `tz_name`, `submission_method` or `confirmed_at` is null. |
| T-05 | `t05_chunk_ai`, `t05_chunk_au`, `t05_chunk_ad` | `INSERT`, `UPDATE` or `DELETE` on `chunk` | Keeps `chunk_fts` in step. `chunk_vector` and `chunk_code` go with their passage by foreign key. |
| T-06 | `t06_requirement_status`, `t06_missing_item_status` | `UPDATE OF status` on `requirement` or `missing_item` | Inserts or replaces a `readiness_recompute` row for that tender. The fold deletes the row after it writes the new snapshots. |
| T-07 | `t07_superseded_readonly` | `UPDATE` on `requirement` | Aborts if the old row is superseded, whether `replaced` or `withdrawn`. |
| T-08 | `t08_accept_needs_source` | `UPDATE OF decision` on `suggestion` | Aborts if the new decision is `accepted` and the checks failed or no source row exists. |
| ADR-0016 | `adr16_directory_serial_only_grows` | `UPDATE` on `pinned_directory` | Aborts if the Authority key is unchanged and the new serial is below the stored one. |

T-06 queues a pending row when a requirement or missing-item status changes. The fold still
computes readiness before every commit. After it writes the snapshots, it deletes the pending
row for that tender, so the queue holds only work the fold has not yet consumed.

The triggers guard against writes that bypass the fold, such as a bug or a hand edit. They
accept every state the fold can reach, so a synced event the domain accepts can always be
stored.

## Constraints

| Rule | Where |
|---|---|
| C-03, pages start at 1 | `CHECK (page >= 1)` on `requirement` and `chunk` |
| C-05, weight above zero | `CHECK (weight_thousandths > 0)` on `requirement` and `readiness_line` |
| C-05, a score is 0, 0.25, 0.5 or 1 | `CHECK (score IN (0, 0.25, 0.5, 1))` on `readiness_line` |
| T-03, a full score has its document or a reason | `CONSTRAINT t03_full_score_needs_proof` on `readiness_line` (ADR-0082) |
| C-06, an open tender has a confirmed deadline | Table `CHECK` on `tender`, and T-04 |
| C-08, one version per sequence number | `UNIQUE (section_id, seq)` on `section_version` |
| C-16, a superseded requirement says how | `CHECK ((superseded IS 'replaced') = (superseded_by IS NOT NULL))`. One that the Authority struck is stored as `withdrawn`, and the events say who struck it and why (ADR-0076) |
| C-17, one open missing item per requirement | Partial unique index `one_open_missing` |
| A missing item's status carries its details | `CHECK` that `resolved` has `resolved_at` and `resolved_evidence`, and `waived` has `waived_reason` and `waived_by` |

The stored names of statuses, kinds and reasons are the names serde gives the domain enums, so
the database uses the same words as the events.

## Differences from the specification's DDL

| Change | Reason |
|---|---|
| Added `sync_event` and `outbox` | The specification names both tables but gives no DDL. |
| `requirement.superseded` (`replaced` or `withdrawn`) beside `superseded_by` | The domain can withdraw a requirement with no successor (`Supersession::Withdrawn`). `superseded_by` alone cannot say that. T-07 checks `superseded`, so it covers both. |
| The C-06 check exempts `closed` as well as `draft` and `shredded`, and also requires `submission_method` | The Authority can withdraw a tender that never opened, so it closes without a deadline. C-06 lists `submission_method` among the required fields. |
| `section_version.object_uri` is `ObjectName::section_version(version_id)` | The event carries no URI. The object name is built from the ID alone (C-19). |
| `section_version.device_signature` and `published_at` dropped | `RecordedEvent` does not carry the envelope signature. `kotev-sync` checks the signature before an event reaches the store, and the signed envelope stays in the Work Pack as `events/<event_id>.json`. The domain has one time per version, `created_at`. |
| `evidence_link` belongs to a requirement: no `version_id`, key `(req_id, ord)` | In the domain, evidence belongs to a requirement. One evidence ID can support several requirements, so `evidence_id` cannot be the key. `ord` keeps the order the manifest gave. |
| `evidence_link.expired` dropped, and T-03 is a constraint on the score and not a trigger on the status | The domain judges expiry at the event's own time. The store sees the event later, sometimes days later. Checking expiry against today would refuse a synced "met" that was valid when it was written. "Met" without a document in date is a true state that counts half (`MetButEvidenceExpired`), and it closes no gate (ADR-0082). |
| T-01 does not forbid `DELETE` on `section_version` | A late event can make the fold refuse a version it had applied, and the row must go. A shredded tender's rows must also be removable. The immutable record of every version is its event in `sync_event`, which forbids both `UPDATE` and `DELETE`. |
| T-01 allows `DELETE` on `sync_event` once the tender is shredded | The specification keeps versions and events "until shred". The purge deletes them (ADR-0024). |
| Added `section_file` and `shredded_work_pack` | Section files live under the store key, so the purge deletes them with the events. The tombstone keeps a shredded Work Pack from taking anything again (ADR-0024). |
| Added T-05 `t05_chunk_au` for `UPDATE` | The specification lists T-05 for insert, update and delete but shows two triggers. |
| T-06 queues `readiness_recompute` and the fold clears it | The specification asks for a pending row. The fold already recomputes on every commit, so the row is a record of unfinished work, not a second scorer. |
| Added `c07_audit_no_update` and `c07_audit_no_delete` | C-07 makes audit events immutable. T-02 alone guards only inserts. |
| `weight` is `weight_thousandths INTEGER` | `Weight` is whole thousandths. A `REAL` column would round. |
| `readiness_snapshot`: `score_bp INTEGER` instead of `score REAL`, integer `snapshot_id` | `Tally::basis_points` is exact. The store has no ID generator, and the snapshot never leaves the PC. |
| Added `readiness_line` | C-05's score check needs a column, and FR-42 shows why each requirement scored what it did. |
| Added `removed_device`, `requirement_share`, `approval`, `review_decision` | They hold parts of `TenderState` the DDL does not show. `requirement_share` and the review decisions appear in the specification's relationship table. |
| `tender`: added `workpack_id`, `outcome`, `round_in_progress` and `round_imported_at`; dropped `blocked_since` | The commit names a Work Pack, not a tender. The other added columns hold `Tender::outcome` and `TenderState::round_in_progress`. The domain has no `blocked_since`. |
| `deadline_change`: added `old_tz_name` and `new_tz_name`; `old_deadline_at` is `NOT NULL` | A domain `Deadline` keeps its zone. Every change has an old deadline, because a change needs a confirmed one. |
| `milestone`: dropped `kind`, the `one_submission` index and `last_sent_at` | The domain's milestones are internal. The submission deadline is on the `tender` row. Send times belong to `reminder_log`. |
| `missing_item`: added `resolved_evidence` and `waived_by` | `MissingItemStatus::Resolved` and `Waived` carry them. |
| `tender_document.readability` is `NOT NULL` JSON, and `addendum_no` is set exactly when `kind` is `addendum` | Every `DocumentAdded` event carries a readability report. `DocKind::Addendum` alone has a number. |
| No `version_requirement` table | `TenderState` does not keep which version set each status, so nothing could fill it. |
| Added `org_policy`, `section_publish` and `job` | `LocalPolicy` and the job queue need somewhere to live. |

## Keyword and vector index

`Store::index_file` writes a file and its chunks in one transaction. It first deletes any file
with the same `file_id` or `path`. T-05 removes the old chunks from the word index, and their vectors and codes go with
them.
`Store::remove_file` drops a file and its chunks.

`keyword_search` keeps only the runs of letters and digits in the query, at most 32 of them.
It quotes each run and joins them with `OR`, so FTS5 operators, column filters, prefixes and
quotes in user text are searched as plain words. Results come in `bm25` order. A query with no
letters or digits returns no hits.

`vector_search` and `index_file` refuse an embedding that is not `EMBEDDING_DIM` (1024) values,
holds a value that is not finite, or is the all-zero vector, with `Invalid`. A vector search
returns at most 4096 hits. It compares the whole vectors of the 500 passages with the closest codes, or of twice as many
as were asked for when that is more (ADR-0095).

## Job queue

A job is `queued`, `running`, `done` or `failed`. `claim_job` takes the oldest queued job of a
kind, marks it running and counts the attempt. `report_job_progress` stores units done and
units in total, so a resumed job can continue. `complete_job` and `fail_job` act only on a
running job and return `NotFound` otherwise. `Store::open` puts every job still marked running
back in the queue, because the run that held it has ended.

## Local policy

`org_policy` returns `OrgPolicy::default()` until a policy is saved. `section_publishable`
returns `false` for a section with no saved choice: FR-86 keeps work private until its owner
marks it publishable. The in-memory `MemoryPolicy` in `kotev-testkit` treats such a section as
publishable.

## Shredding a tender

A shred removes the tender from this PC (FR-23, FR-88,
[ADR-0024](../adr/ADR-0024-harden-the-event-fold-against-a-modified-client.md)). The purge
runs in the commit that applies the shred, or in the first commit after the Work Pack's last
event has left the outbox. The PC that writes the shred keeps the tender until the shred event
is uploaded, because that event is sealed under the tender's key. `shred::purge` takes these
steps in that one transaction:

1. Delete the Work Pack's `sync_event` rows, and with them its `outbox` rows through
   `ON DELETE CASCADE`. This step comes first because T-01 lets an event go only while its
   `tender` row says shredded.
2. Delete the `tender` row, which takes every read model below it through `ON DELETE CASCADE`.
3. Delete the Work Pack's `content_key` rows.
4. Delete the Work Pack's `section_file` rows.
5. Write the `shredded_work_pack` tombstone.

After the commit the store empties its write-ahead log, which still held the pages as they
were. A test reads every decrypted page of the store file after a shred and finds no title, no
requirement quote, no draft and no key of the tender.

A tombstoned Work Pack takes nothing again. A commit with new events for it fails with
`SHREDDED`, `KeyVault::store` refuses its keys with `SHREDDED`, and `SectionFiles::keep` skips
its section files.

### The keys

`KeyVault::shred` on the store deletes every `content_key` row of a Work Pack, then runs
`PRAGMA wal_checkpoint(TRUNCATE)`. `KeyVault::delete` does the same for one row.

After either returns, no page of the store file and no frame of its write-ahead log holds the
key. `secure_delete` zeroed the row in its page. The checkpoint copied that page into the store
file and cut the log, which still held the page as it was, to zero bytes. A test stores keys,
reads every decrypted page of the file, finds them, shreds, and reads every page again.

If the checkpoint cannot run, the call returns `SHRED_INCOMPLETE`. The rows are gone and the
call is safe to run again.

What can remain is outside the file: disk blocks the file system freed without overwriting,
such as the truncated log's old blocks or blocks an SSD remapped, and any earlier copy or backup
of the store file. Those are ciphertext under the store key.

## Known limits

- Each commit compares every read-model row of the tender with the state. The cost grows with
  the size of the tender. It has not been measured beyond the 30 events of the test tender.
- Deleting and inserting a superseded requirement again also deletes the local suggestions for
  it, through `ON DELETE CASCADE`. This happens only when a late event undoes a supersession.
- An event that reuses an identifier of another Work Pack's tender fails the whole commit with
  `Conflict`. Its batch is not stored, so the same receive fails again until the event is
  removed from the batch.

## Names and keys (migration 0007, ADR-0030)

- `event_id`, `workpack_id` and `version_id` are 32-byte SHA-256 names written as 64 lower-case
  hex characters. A tender's ID is its Work Pack ID; there is no separate tender ID.
- `sync_event` and `outbox` are keyed by (`workpack_id`, `event_id`), and `section_file` by
  (`workpack_id`, `version_id`). No key spans Work Packs.
- Every read-model table is keyed by `tender_id` first, with composite foreign keys: documents,
  deadline changes, sections, versions, requirements, shares, evidence, missing items,
  milestones, approvals, reviews, readiness lines and snapshots. So are the local tables that
  hang off them: `suggestion`, `notification`, `reminder_log` and `staged_trigger`.
- `shredded_work_pack` holds `workpack_id` and `shredded_at` only.
- Migration 0007 copies events, outbox rows, section files and tombstones, and leaves the read
  models and the rows that hang off them empty; the next commit rebuilds the read models.
  Suggestions, reminder logs and readiness history on a developer store are lost. Nothing has
  been released.

## The statement and the fold (migration 0008, ADR-0032)

- An event's payload is `{rules, salt, author_key_id, office, own_prev, after, written_at,
  order, key_commitment, body}`, `key_commitment` only in a creation or a rotation (ADR-0048). `own_prev` names the author device's previous event; `after` names up to 64
  heads the author held; `order` is the sequencer's apply order for the batch a spine event
  closes, and empty otherwise. There is no sequence number and no logical clock, so migration
  0008 drops `sync_event.hlc`. Stores written under the earlier statement shape do not parse.
- New bodies: `HandOver { to }`, `TakeOver { from, keep }` and `ShredConfirmed { request }`.
  `TenderCreated` names the `sequencer`; `KeyEpochRotated` carries `{ new_epoch, removed }`.
- A stored event carries `attested`, set when the recovery key attests it, outside its name.
- `Commit::fold` carries the fold, and with it `fold.shredded`, the `Shredded` proof. The store
  purges a Work Pack only with that proof.
- The read model's `removed_devices` is a set of devices; no cut-off numbers are stored.
- Migration 0009 lets trigger T-01 allow one update of a stored event: `attested` from false to
  true. Both stores and `WorkPackService::receive` keep the attested copy of a name whichever copy
  arrived first, so the attestation cannot depend on arrival order (ADR-0033).

## Attestation, first-held times and envelopes (migration 0010, ADR-0034)

- `sync_event.first_held_at` is this PC's clock when it first held the event. The confirmation
  rule for a retention shred reads it. Trigger T-01 lets it be set once and never changed.
- A stored event carries `attestation`, the recovery key's signature over its name, or none. T-01
  lets a stored event change only by gaining one.
- `sync_envelope` keeps each event's sealed envelope bytes, so a PC can put back exactly the object
  a listing lacks. A purge deletes a Work Pack's rows.
- The signed directory lists the organisation's recovery public key as
  `{agreement, attesting}`: the first wraps tender keys for the recovery slot, the second checks
  attestations. A directory that changes it is refused, unless each kit attested the next one. The list
  `earlier_attested` then names the events that an earlier kit attested, on the word of the kit in force (ADR-0091).
- `attested_event` notes every event of the organisation that a kit attested, for that list. A purge leaves its rows,
  because an early deletion is such an event. A row holds the event's name alone, a salted hash.
- The OS key store holds, per Work Pack, the last own event a listing showed as uploaded
  (`SecretName::OwnHistory`). The key store has no compare-and-set, so one process at a time
  writes the record: `App::open` takes an exclusive lock on `kotev.lock` in the data folder and
  holds it while the app runs, and a second process, the window or the headless reminder run, is
  refused with `StartError::DataFolderInUse`. The operating system releases the lock when the
  process ends, a crash included
  ([ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)).

## Narrow sync reads (migration 0011, ADR-0042)

A sync runs on every Work Pack every few minutes, so a sync that brings nothing new reads no
Work Pack in full. Migration 0011 adds four indexes on `sync_event`, and `WorkPackStore` has a
narrow read for each:

| Index | Columns | Read |
|---|---|---|
| unique key | (`workpack_id`, `event_id`) | `event_ids`: the names held, compared with the listing |
| `sync_event_by_type` | (`workpack_id`, `event_type`) | `events_of_type`: shred requests, section versions, the creation |
| `sync_event_by_device` | (`workpack_id`, `device_id`) | `events_of_device`: this PC's own events, when it has no own-history record |
| `sync_event_by_own_prev` | (`workpack_id`, `json_extract(event, '$.payload.own_prev')`) | `next_own_events`: the own events written after the own-history record |
| `sync_event_by_first_held` | (`workpack_id`, `first_held_at`, `event_id`) | `held_since` for the clock alert, and `first_held` without reading the rows |

A pull reads every event only when it takes a new one, because `receive` folds the whole Work
Pack. Measured at 50,000 events in the encrypted store: a sync that brings nothing new went from
about nine full reads and three folds (9 to 35 seconds on a loaded test machine) to the names
(about 0.1 seconds) and index lookups. The desktop's `App::sync` also folds a Work Pack, but
only while this PC does not remember it yet, to learn whether it now holds the tender
(ADR-0045).

## Key commitments and first-listed times (migration 0012, ADR-0048)

- The payload of the creation and of a rotation carries `key_commitment`: SHA-256 over
  `Framed("KotevIQ/key-commitment/v1", [epoch as 4 little-endian bytes, the 32 key bytes])`, as 64
  hex characters, for the epoch the event starts. It is left out of every other payload, so their
  bytes and names are unchanged. The creation's commitment is in the hash its name, the Work
  Pack's ID, is made of, so every Work Pack's ID changed with it. A PC keeps a granted key only
  when the event that started its epoch commits to it. The `TenderCreated` and `KeyEpochRotated`
  bodies are unchanged.
- `device_listed` (`device_id` primary key, `first_listed_at`): when this PC first saw each device
  in a directory it enrolled with or adopted, by its own clock then. A row is written once and never
  changed. It belongs to the organisation, so no purge deletes it. The take-over proposal reads it
  (`WorkPackSync::take_over_proposal`).
- A set-aside file in the shared folder is named `.set-aside.<its file name>.<SHA-256 of its bytes>`.

## Portable Authority decision trail (migration 0039, ADR-0108)

- Adds `transferred_decision`, `imported_decision_trail`, `decision_trail_outbox`, and `sent_decision_trail` with `ON DELETE CASCADE` on `tender(tender_id)` and explicit deletes inside `shred.rs::purge` (`C-15`).
- `transferred_decision` stores `from_device_id`, `suggestion_id`, `step_index`, `req_id`, `text`, `origin`, `decision`, `decided_at`, `decided_by`, `reason`, and `lead` — never source file names, paths, or passages (`C-19`).
- `sent_decision_trail` keeps the strictly monotonic non-negative `last_written_at` per tender across outbox clears so repeat handovers never collide on immutable hosted slots.
- Keeps transferred rows separate from `suggestion` and `suggestion_source` so `Final Polish` and `release_bid` cannot accept or release unsourced texts (`C-09`).

## Rotated binary short codes (migration 0035, ADR-0099)

- `chunk_code` keeps the same 128-byte steady-state width per chunk as migration 0034 (ADR-0095);
  the migration transaction itself uses temporary journal/page space while rewriting existing rows.
- `rotated_binary_code` applies deterministic Rademacher sign flips (`RADEMACHER_SIGNS`) followed by
  a 10-stage Fast Walsh-Hadamard Transform across all 1,024 dimensions before taking sign bits,
  reducing Hamming-distance collapse on anisotropic dense embeddings (though extreme anisotropic
  inputs can still share sign bits).
- `Migration::Rust` v35 runs `reencode_chunk_codes`, reading `chunk_vector` in 1,024-row batches
  and replacing `chunk_code` rows inside the migration transaction.
