---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# The take-over proposal comes from a team PC as a code read aloud, and the window keeps what its last pass found

## Context and Problem Statement

[ADR-0031](ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md) sets the owner's
rule: after an Authority PC is lost, nothing its thief writes changes anything on any PC, and the
take-over needs two of the three recovery shares.
[ADR-0048](ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)
closed, in the crates, an attack an independent review proved: the thief sets the stolen PC's
clock back, and a take-over proposed from event times (`written_at`) keeps its back-dated
withdrawal (B1) or retention request, which the creating PC then confirms 91 days later (B3), and
names an honest PC that first wrote after the loss for removal (P2).
`WorkPackSync::take_over_proposal` answers instead on a team PC that synced before the loss, from
that PC's own clock. The desktop composition root lagged in three places:

- **The attack was still reachable through the app.** The new PC proposed with
  `App::proposed_keep` and `App::proposed_removals`, which read `written_at` through
  `WorkPackService::proposed_keep` and `proposed_removals`, kept only as shortcuts.
- **The new refusals reached the interface by their kind alone.** `NOT_SYNCED_BEFORE_THE_LOSS`
  read "That item is not on this PC.", and `TAKE_OVER_UNSEALABLE` read "KotevIQ cannot accept
  this input." The same held for `KEY_NOT_COMMITTED`, `CREATION_DOES_NOT_OPEN` and
  `RECOVERY_PULL_FAILED`.
- **The window dropped what each pass found.** ADR-0047 left a shortcut in `WindowTick`: N-17,
  N-19 and a failed pass reached no command. ADR-0048's `Reports::succession_unchecked`, the
  changes of sequencer the capped report did not check, reached no command either.

The proposal is made on one PC and used on another, by two people on a call, with no new
transport. How does it travel, and how does the interface learn what the window found?

## Considered Options

- **Where the proposal is made.** Keep the new PC's functions, reading first-held times instead
  of `written_at`; or have a team PC make it with `WorkPackSync::take_over_proposal`.
- **How the event to keep travels.** Its ID as 64 hexadecimal characters read aloud; a code in
  the form the product already reads aloud (Crockford base32 in groups of five with a checksum,
  `kotev_crypto::readable`); a text the team PC exports and signs with its device key, checked
  on the new PC against the directory; or an exported text with a short check code read aloud,
  as enrolment does with the directory file.
- **How the PCs to review travel.** Their device IDs read aloud; or their key holder and role
  from the newest directory, which both PCs hold.
- **How the new refusals reach the interface.** By their kind, as before; or one `ErrorCode`
  each, as [ADR-0039](ADR-0039-enrol-a-new-pc-from-the-app.md) did for enrolment.
- **Where the window's findings go.** A field of `sync_status`; or a new read-only command, with
  its permission, capability, isolation hook entry, schema and fixture; and, for either, the last
  pass only, or every finding since the window opened until someone reads it.

## Decision Outcome

Chosen: the team PC proposes, the event to keep travels as a code read aloud, the PCs to review
by key holder; one error code per refusal; and the last pass in `sync_status`.

- **The team PC proposes.** `App::take_over_proposal(workpack_id, lost, lost_at, successor)`
  pulls with the app's own pull, so what that pull finds is raised with the next sync, then
  returns `WorkPackSync::take_over_proposal` unchanged: `keep` (`ProposedKeep::Event`,
  `Nothing` or `Unknown`), `removed` (the lost PC) and `review` (PCs first seen in a directory
  adopted since the loss). On the new PC it is refused with `NOT_SYNCED_BEFORE_THE_LOSS`.
  `App::take_over(workpack_id, keep, removed, shares)` is unchanged and takes the confirmed
  values. Reading first-held times on the new PC was not taken: it first held everything after
  the loss.
- **The event to keep travels as a code.** `keep_code(keep)` writes `keep` with
  `readable::encode` under its own purpose tag, `KotevIQ/take-over-keep/v1`: 58 symbols in groups
  of five, two fewer than a recovery share's code, which the same ceremony already has people
  type. 32 zero bytes stand for keeping nothing, since no event's name is 32 zero bytes. The team
  PC's key holder reads it on the call, and the new PC's types it; `keep_from_code` refuses a
  typing error with `CODE_CHECKSUM`. Hexadecimal was not taken: it has no checksum, so a slip
  surfaces as an obscure refusal of the take-over. The signed export was not taken: it needs a
  new signed object, a parser at a trust boundary and a file to move, and the person on the new
  PC still has to judge whose PC signed it. The exported text with a check code was not taken: it
  is the same reading aloud plus a file.
- **The PCs to review travel by name.** Both PCs hold the newest directory, so the two people
  name each PC to review by key holder and role, and the person on the new PC removes those
  nobody recognises. Device IDs are 26 symbols each and mean nothing to a person.
- **Each refusal says what to do.** `ErrorCode` gains `NotSyncedBeforeTheLoss`,
  `TakeOverUnsealable`, `KeyNotCommitted`, `CreationDoesNotOpen` and `RecoveryPullFailed`, each
  with a fixed sentence that names the next step, such as "Ask for the proposal on a team PC that
  did." One table in `error.rs` maps them, and `NOT_ENROLLED`, before the mapping by kind. The
  codes cross to the interface in `schema.ts` and the errors fixture. No screen shows them, and
  no other code has locale text outside the enrolment screen, so none is added.
- **The window keeps its last pass.** `SyncReport::succession_unchecked` names the changes of
  sequencer left unchecked across a round's pulls; N-17 was already raised for them, as for any
  new fold report. Each pass, the window's and the headless run's, returns a `PassView` and
  stores it in the `App`: when the pass started, N-17, N-19, how many changes of sequencer were
  left unchecked, and the failure, the sync's first. The window no longer throws away a result,
  and the headless run exits with failure when the `PassView` names one. `sync_status` returns it
  as `last_pass` until the next pass; it is `None` before the first. The interface polls
  `sync_status` every 30 seconds and a pass runs every 60, so each pass is seen. The main window
  already calls `sync_status`, so no capability, permission or isolation hook entry changes. A
  new command was not taken for that reason. Keeping findings until read was not taken: a read
  would change state, and N-17 already reports only what is new.
- **The old functions are deleted.** `App::proposed_keep`, `App::proposed_removals` and
  `WorkPackService::proposed_removals` are deleted, and their callers take the team PC's
  proposal. `WorkPackService::proposed_keep` stays, marked as a shortcut: three tests in
  `crates/kotev-sync/tests/succession.rs` call it, and another owner edits that crate now.

## Consequences

- Good, because through the app, too, a back-dated withdrawal or retention request of the thief
  is never kept, and an honest PC that first wrote after the loss is never proposed for removal.
- Good, because the one value a person cannot name travels in the form the ceremony already
  uses, with a typing error refused before anything is written.
- Good, because each refusal of the take-over and of key grants tells the person what to do, and
  the interface can read what the window's last pass found.
- Bad, because the take-over now needs a team PC that synced each tender before the loss, and its
  key holder on the call. A tender no team PC held before the loss gives no code: its take-over
  waits for one that did.
- Bad, because the code is not bound to a tender. A code read for one tender and typed into
  another names an event that tender does not hold, and the take-over is refused.
- Bad, because the proposal pulls twice: the app's pull, whose report is kept, and the crate's.
- Bad, because a finding lasts one pass. If the interface does not ask during the next minute,
  for example while the web view's timers are slowed, it is replaced, and an N-17 reports only
  what is new.
- Bad, because the five sentences are English only, as every other refusal outside enrolment.
- Bad, because `WorkPackService::proposed_keep` stays until `kotev-sync`'s tests stop calling it.
- Neutral, because the `sync_status` fixture is now taken after one pass of the window, so its
  `last_synced_at` is that pass's time.
- Neutral, because the release-only sync cost test now compares a sync that brings nothing with
  the Authority Desk, which reads the Work Pack once and folds it, instead of `proposed_keep`,
  which read it twice, and fails at 1.0 instead of 0.5.

## Confirmation

- Red against the old app functions, green now, in `apps/desktop/src-tauri/tests/succession.rs`,
  each across the four PCs of the team and the new Authority PC:
  - `b1_a_withdrawal_the_thief_back_dated_to_before_the_loss_is_not_kept_and_stands_on_no_pc`.
    Before, the withdrawal stood on the new PC. It also checks that the new PC is refused with
    `NotSyncedBeforeTheLoss` and that the proposal's own pull is raised with the next sync.
  - `b3_a_retention_request_the_thief_back_dated_is_not_kept_and_91_days_later_no_sync_purges_the_tender`.
    Before, the creating PC's ordinary sync 91 days later confirmed the request and the new PC
    purged the tender.
  - `p2_an_honest_pc_that_first_wrote_after_the_loss_is_never_proposed_for_removal_at_most_listed_for_review`.
    Before, the finance lead's document was gone on the new PC. Now the finance lead's PC is on
    no list, and a PC the Authority listed shortly before the loss is listed for review only.
- The four earlier take-over tests in `succession.rs` take the proposal from the bid manager's PC
  through the code. In the P1 test both puppets are now listed for review, not proposed for
  removal, and the person removes them.
- New: `app::tests::adr_0049_a_keep_read_aloud_names_the_same_event_and_a_typing_error_is_refused`,
  `app::tests::adr_0049_a_change_of_sequencer_left_unchecked_raises_n_17_and_is_named_from_every_pull`,
  `error::tests::adr_0049_each_take_over_and_key_refusal_reaches_the_caller_with_a_sentence_of_its_own`,
  `views::tests::adr_0049_a_pass_keeps_both_alerts_what_was_left_unchecked_and_the_syncs_failure_first`,
  and in `tests/reminders.rs`
  `adr_0049_what_the_windows_pass_found_is_readable_from_the_sync_status_afterwards` and
  `adr_0049_a_pass_that_failed_says_why_in_the_sync_status`. The first also checks that the
  file it plants, which no PC signed, is set aside by the pass. The contract test takes the
  `sync_status` fixture after one real pass of the window, and the interface's fixture test
  parses it with the new schema.
- `uc_13_a_take_over_from_the_sequencer_this_pc_sees_cuts_a_thiefs_hand_over_to_a_puppet_on_every_pc`
  also types a code for an event the tender does not hold: the take-over is refused, writes
  nothing, and the right code typed next takes over.
- Each of 18 mutations of the new rules makes a test fail: skipping the proposal's own pull,
  naming this PC as the successor, writing or reading the code for keeping nothing wrongly,
  telling each of the five refusals by its kind, two refusals sharing a sentence, not keeping the
  pass, hiding it from `sync_status`, dropping N-17, N-19, the unchecked count or the failure,
  naming the due check's failure before the sync's, and reading unchecked changes from this
  round's own pulls only.
- `a_sync_that_brings_nothing_new_costs_less_than_reading_the_work_pack_once`, in release on four
  cores loaded by other work, median of five syncs a run: a sync that folds each tender it holds,
  as syncs did before ADR-0045, took 1.42 and 1.49 times as long as the Authority Desk, and the
  sync now took 0.54, 0.41 and 0.43. At the old threshold of 0.5 the first of those runs failed.
- With every `#[cfg(unix)]` in the test files switched off, as a Windows build sees them,
  `cargo clippy --workspace --all-targets --locked -- -D warnings` passes.
- The red and green runs, the mutation script and its results are kept locally in
  `.audit/evidence/wj/`.
