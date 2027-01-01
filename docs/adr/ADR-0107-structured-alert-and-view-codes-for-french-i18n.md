---
status: accepted
date: 2027-01-02
decision-makers: AI agent, for the repository owner to review
---

# Structured alert and view codes for French window localization (`G-23`)

## Context and Problem Statement

`G-23` recorded that a French desktop window still rendered English prose produced by the Rust core
(notably in-app alert summaries, scheduled alert labels, win-theme empty/unread states, missing
mailbox subjects, readiness trend labels, deadline-change fallback reasons, and pilot model notes),
marking several of them with `lang="en"` ([ADR-0064](ADR-0064-rare-acts-name-people-and-files-shared-by-the-team-carry-a-signature.md)).
Meanwhile, `APPROVED_PRIVACY_WORDING` (spec 4.3) and `DiagnosticLog` intentionally remain `lang="en"`
until approved French wording exists or support diagnostics are localized.

## Considered Options

- **Option A — Keep sending English strings from Rust and translate via regex in the UI:** brittle,
  impossible to localize dates/plurals/bands properly, and violates core/UI separation.
- **Option B — Add nullable `detail_json` (`Migration 0038`) and emit typed tagged enums across view DTOs:**
  preserves every existing `in_app_alert.dedupe_key` byte-for-byte, keeps pre-Migration-0038 rows
  readable via `AlertDetail::Legacy`, eliminates English prose from new core responses, and lets
  the UI format all values with `i18next` and `Intl` in both English and French.

## Decision Outcome

Chosen option: **Option B**.

1. **SQLite Migration `0038` (`crates/kotev-store/migrations/0038_structured_in_app_alert_detail.sql`).**
   - Adds nullable `detail_json TEXT` to `in_app_alert` without modifying `summary TEXT NOT NULL`
     or `dedupe_key TEXT NOT NULL UNIQUE`.
   - Pre-Migration-0038 rows keep `detail_json = NULL` and decode as `AlertDetail::Legacy { summary }`;
     malformed post-Migration-0038 `detail_json` returns `PortErrorKind::Corrupt` rather than masking
     corruption as legacy text.
   - New alerts encode `detail_json` via `new_in_app_alert(...)` (returning `PortResult<InAppAlert>`,
     never swallowing serialization errors) and write only the alert code (for example `"N-07"`)
     into `summary`.
2. **Typed `AlertDetail` enum (`apps/desktop/src-tauri/src/alert_detail.rs`).**
   - Replaces `InAppAlertView.summary` with `detail: AlertDetail` covering all 21 structured alert
     variants (with `ReleaseApproved.release: Option<ReleaseMeta>` pairing `round` and `insertions`)
     plus `Legacy` fallback.
   - Updates all 20 `new_in_app_alert` call sites across 16 `in_app_alert` codes
     (`N-01`, `N-02`, `N-03`, `N-05`–`N-15`, `N-18`, `N-20`) across `app.rs`, `ceremonies.rs`,
     `operations.rs`, `reminders.rs`, `retention.rs`, and `views.rs` while keeping every `code`,
     `tender_id`, `recipient_key`, `created_at`, and `dedupe_key` unchanged.
3. **Structured codes across remaining view DTOs.**
   - `ScheduledAlertView`: replaces `label` with `subject: ScheduledAlertSubject` (`deadline`,
     `milestone { name }`, `clock_skew { offset_minutes }`, `sync_contested { unchecked }`).
   - `WinDraftView`: adds `unread: Vec<Department>` so empty and unreadable drafts render localized
     guidance in EN/FR.
   - `MailHit` / `PstHit`: changes `subject` to `Option<String>` (removing `"(no subject)"`).
   - `ReadinessPointView`: changes `label` to `ReadinessPointLabel` (`snapshot { number }`,
     `latest_pass`).
   - `DeadlineChangeView`: changes `reason` to `Option<NonEmptyText>` (removing hardcoded
     `"Deadline revised by Authority"`).
   - `PilotMetricsView` / `ModelInventoryView`: drops redundant `dataset_note` (UI switches on
     `dataset_kind`), replaces `role` with `ModelRoleCode`, and replaces `status_note` with
     `ModelStatus`.
4. **Frontend rendering and strict `lang="en"` scoping.**
   - Updates `apps/desktop/src/bindings/schema.ts`, `memory.ts`, `sample-data.ts`,
     `sample-scenarios.ts`, `in-app-alerts.tsx`, `AlertsScreen.tsx`, `BidTools.tsx`,
     `ReadinessScreen.tsx`, `PilotMetricsScreen.tsx`, and `shared/i18n/{en,fr}.json`.
   - Keeps `lang="en"` only on `<option value="en" lang="en">`, `APPROVED_PRIVACY_WORDING`
     (`Shell.tsx`), `DiagnosticLog` (`ThisPcTools.tsx`), and `AlertDetail::Legacy` rows
     (`in-app-alerts.tsx`).

## Consequences

- Good, because French windows render every new in-app alert, scheduled alert subject, win-theme
  empty/unread notice, missing mail subject, readiness trend label, deadline revision fallback,
  and pilot model status in natural French with checked orthotypography.
- Good, because upgrades from earlier SQLCipher stores never duplicate alerts (`dedupe_key`
  unchanged) and still display pre-Migration-0038 rows safely marked `lang="en"`.
- Neutral, because `APPROVED_PRIVACY_WORDING` stays English until spec 4.3 French wording is
  approved, and `DiagnosticLog` stays English for technical support triage.

## Confirmation

- `migration_0038_preserves_legacy_in_app_alerts_and_stores_detail_json`
- `fr_105_and_in_app_alerts_deduplicate_and_aggregate_per_department`
- `alert_detail_round_trips_all_structured_variants_and_falls_back_on_legacy`
- `fr_17_search_mbox_returns_none_when_subject_is_missing_or_blank`
- `fr_91_the_win_draft_quotes_only_this_organisations_record`
- `apps/desktop/src/shared/in-app-alerts.test.tsx` (EN/FR, all 21 structured variants + `legacy`, zero missing keys, `axe`-clean)
- `alerts.test.tsx`, `bid-tools.test.tsx`, `counting.test.tsx`, `readiness.test.tsx`, `pilot-metrics.test.tsx`, `workspace.test.tsx`, `locales.test.ts`
