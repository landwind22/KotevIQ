---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# Store reminder rows, claim each send before it leaves, and log every attempt

## Context and Problem Statement

[ADR-0028](ADR-0028-one-reminder-tick-and-a-mode-b-send-bound-to-its-provider.md) made
`kotev_deadline::schedule::tick` the one entry point that decides which reminder rows to cancel,
escalate, create and send. Nothing in the product stored those decisions. The store had a
`notification` table and no API for it, and the desktop's headless `--deliver-due` run was called
with no rows and dropped three of the four lists. So the product could not send one reminder.
It also passed every tender's rows to every tender's tick, which would have cancelled other
tenders' reminders once cancellations were stored. How do the engine's decisions reach the store,
and how is one reminder kept from being sent twice by the app and the headless run?

## Considered Options

- Inherent methods on `Store`, with a compare-and-swap claim and a claim token only the store can
  make.
- A new port in `kotev-app` implemented by the store.
- A lock file shared by the app and the headless run.

## Decision Outcome

Chosen option: inherent methods with a claim token, because the desktop already holds the
concrete `Store`, a port with one implementation and one caller adds a layer for nothing, and
the database's own write transaction is the one place both processes already share.

- Migration `0006_reminders.sql` rebuilds `notification`, which no earlier version wrote. It adds
  `deadline_at`, `generation`, `claimed_at` (set exactly when the status is `sending`) and
  `retry_at` (set exactly when the status is `failed`). It drops `payload`: the message is built
  from the tender at send time, so no row keeps tender text (C-12). `dedupe_key` stays unique,
  so storing one tick twice changes nothing.
- `Store::apply_reminder_tick` stores one tick's cancel, escalate and create lists in one
  transaction. A row moves only while it is still scheduled or failed.
- `Store::claim_reminder` is a compare-and-swap inside a write transaction, judged as of `now`, so
  a claim whose lease lapsed can be taken over. It returns a `Claim` with private fields.
  `Store::record_reminder_attempt` takes that `Claim`, writes the log row and the new status in
  one transaction, and moves the row only while the row still holds that claim. Nothing can be
  recorded without a won claim.
- `reminder_log` holds the route, the late flag, the attempt time and a provider reference or a
  fixed error text. The attempt type has no field for the message or the address.
- `App::deliver_due` reads each Work Pack's own rows, ticks, stores the lists, ticks again when it
  created rows, then claims, sends and records each due external row. A Work Pack that fails does
  not stop the others; the run still reports the first failure.
- A due external row with no route or no address is logged as a failed attempt and escalated, so
  the Authority Desk shows it. Before, such rows were dropped and then cancelled at the deadline.
- `kotev-store` may not depend on `kotev-deadline` (the layer rule), so it mirrors the engine's
  row types (`ReminderRow`, `ReminderSlot`, `NewReminder`) and the desktop converts both ways.
- New row and attempt IDs are UUIDv7 made in SQL: the time from `now`, the rest from
  `randomblob(10)`.

This resolves the ADR-0028 consequence "the desktop's headless run still ignores the tick's
cancel, escalate and create lists".

## Consequences

- Good, because two processes can no longer send one reminder twice. The claim is proved with two
  store handles on one file racing behind a barrier: exactly one wins, in 20 of 20 runs.
- Good, because a missing route is visible on the Authority Desk instead of silent.
- Bad, because no route settings and no key holders' addresses are stored yet. Until they are,
  every due external reminder is escalated on its first run, and that escalation is permanent for
  that row.
- Bad, because the escalation does not yet email the Authority, and in-app and OS rows are never
  claimed, so they are cancelled at the deadline as before.
- Bad, because the mirrored types must be kept in step with the engine by hand. Moving the plain
  reminder types into `kotev_domain::notification` would remove them.
- Bad, because a crash after a message left and before the record sends it again after the lease.
  The design accepts a duplicate and never a miss.
- Open: `reminder_log` has no `device_id`, so the standby-sender rule cannot read the log yet.

## Confirmation

- `crates/kotev-store/tests/reminders.rs`: `e_02_a_tick_applied_twice_leaves_the_same_table`,
  `e_10_two_senders_on_one_store_file_claim_a_reminder_and_exactly_one_wins`,
  `e_10_a_claim_that_lapsed_is_taken_over_and_only_its_new_holder_moves_the_row`,
  `uc_02_a_work_pack_lists_only_its_own_reminders_and_a_tick_moves_only_its_rows` and
  `c_12_the_reminder_tables_have_no_column_for_a_message_or_an_address`.
- `apps/desktop/src-tauri/tests/reminders.rs`:
  `e_10_every_owed_reminder_is_sent_once_and_recorded_from_confirmation_to_the_deadline`,
  `e_10_a_crash_between_the_claim_and_the_record_sends_the_reminder_again_after_the_claim_lease`
  and `e_02_a_tick_for_one_tender_never_touches_another_tenders_reminders`.
- 19 deliberate rule breaks in a private copy each turned a test red.
