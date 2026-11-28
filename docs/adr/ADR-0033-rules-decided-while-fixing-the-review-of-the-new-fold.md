---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# Settle the rules the independent review of the new fold exposed

## Context and Problem Statement

An independent reviewer attacked the new fold
([ADR-0032](ADR-0032-fold-a-tender-along-the-sequencers-spine.md))
by running code, including a differential test against the executable model the design was
attacked in. It proved eleven findings. Two were high in effect today: one insider could keep
every other PC's work out of every batch by flooding heads whose names it had ground to sort
first, and one honest PC writing 2,000 events offline made every fold take about 15 seconds on
every PC, because a fork report walked a device's chain for each pair of its events. Others: which
copy of an event arrived first decided the recovery attestation; an event could be judged twice
after crossing changes of sequencer; a take-over could leave a removed device as sequencer; a
thief could slow every fold with requests nobody confirmed; a removed PC's flood cost every PC
memory; and `enrol` accepted a directory that changed a listed entry. Which rules settle them?

## Decision Outcome

- **Drafting names every device first.** An honest draft's `after` is its own previous event, the
  spine tip, each other device's newest event that neither waits nor is removed, then other heads
  by name, up to 64. One device's heads can no longer crowd another device's work out of the next
  batch.
- **A stale change of sequencer never counts.** A take-over that a change the spine already
  accepted has in its past lost there and is not accepted later. So every event is judged exactly
  once. When the last change of sequencer saw all the others, it wins: its writer took over
  knowing them, through the recovery ceremony.
- **A take-over whose kept chain removes its own writer does not count**, and the walk tries the
  next valid one. No removed device is the sequencer.
- **Forks are found in linear time.** One pass numbers each device's chain of own events; a sorted
  sweep per batch reports the same forks the pairwise rule did.
- **The attestation is merged at the store and in `receive`.** An attested copy of a name replaces
  a held unattested copy, whichever arrived first, and the fold is recomputed. Migration 0009 lets
  trigger T-01 allow exactly that change of a stored event.
- **Only requests that could become final are folded**, and the cost metric counts that work.
- **Only events a rule reads keep their causal past in memory**: Authority-office events,
  confirmations, creations and the events a take-over keeps.
- **`enrol` keeps every listed entry**, as `adopt` does. A replacement Authority PC's directory
  keeps the old Authority PC listed, inactive.
- **A tenure starts at an accepted change of sequencer**, not at any take-over body.
- **Admitted, not fixed.** The tombstone time can differ between PCs only when the set holds two
  final shred requests and a PC purged before it held the earlier one; the software will write a
  retention request only when none is pending. A removed device's confirmation that has not seen
  its removal still counts, because a purge cannot be undone; closing it would add a sequencer
  round to every retention shred.

## Consequences

- Good, because each finding has a test that failed on the first build of the new fold for the reviewer's reason and
  passes now, the differential test against the model shows zero disagreements over 75,000 folds,
  the deep property run passes 2,000 histories, and convergence through `receive` held over 16,193
  calls.
- Good, because the fold is about ten times faster on an honest tender: 50,000 events in 0.33 s
  and 51 MB, against 3.27 s and 335 MB.
- Bad, because a confirmation storm still costs one walk per refused confirmation (about
  135 microseconds each), and a take-over storm one walk per take-over. The first is bounded by
  the first counted confirmation, which purges; the second needs the recovery key.
- Bad, because one deliberate rule break survived: a take-over refused in one tenure of a device
  that stays refused in a later tenure of the same device. No test or generated history reaches
  that case.
- Bad, because pull still skips a name the store holds, so a later attestation of a held event
  needs its own path to `receive`. The next unit adds it.

## Confirmation

- `crates/kotev-domain/tests/fold_scenarios.rs` and `fold_invariants.rs`:
  `one_insiders_flood_of_heads_never_keeps_another_pcs_work_out_of_the_next_batch`,
  `a_flood_never_keeps_others_out_of_the_next_batch_holds`,
  `a_change_of_sequencer_in_the_past_of_the_last_change_never_counts_again`,
  `every_event_has_exactly_one_verdict`,
  `a_take_over_whose_kept_chain_removes_its_writer_does_not_count`,
  `a_long_chain_closed_in_one_batch_folds_in_near_linear_time_and_is_contested_only_beside_a_fork`,
  `a_refused_take_over_body_on_the_thiefs_chain_does_not_start_its_tenure`,
  `i9_a_storm_of_requests_nobody_confirmed_is_never_folded_again`.
- `crates/kotev-app/tests/service.rs`:
  `an_attested_copy_counts_whichever_copy_of_its_name_arrived_first`.
- `crates/kotev-store/tests/`: `the_store_keeps_the_attested_copy_of_a_name_whichever_copy_arrived_first`
  and `t_01_a_stored_event_changes_only_by_gaining_the_recovery_keys_attestation`.
- `crates/kotev-crypto/src/enrolment.rs`:
  `enrolling_again_or_re_pinning_never_takes_a_directory_that_changes_a_listed_entry`.
