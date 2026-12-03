---
status: accepted
date: 2026-12-03
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# A take-over cuts the spine back to the event it keeps, and a restored sequencer can re-anchor

## Context and Problem Statement

[ADR-0034](ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md) lets a new
Authority PC take over a tender from a lost one with two of the three recovery shares, keeping
the lost PC's events written before the loss and nothing after. The independent review of that
change proved, by running code, three ways around it:

- **F2, a puppet.** A thief holding the stolen sequencer hands the role to a second Authority
  device it listed. The take-over then had to name the puppet as `from` and keep one of its
  events, so everything the thief and the puppet wrote after the loss still counted.
- **F3, the successor rotated out.** The thief, still the sequencer, rotates the successor's own
  device out of the tender before the ceremony. The successor's honest take-over had that
  rotation in its past, so the fold refused it, and the thief could repeat this for every PC.
- **F9, a restored sequencer.** A sequencer restored from a backup, whose last own event was lost
  everywhere, could never write again: its own-history guard refused every draft, and a
  take-over from itself was not valid.

The owner's rule ([ADR-0031](ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md))
is that a lost or stolen Authority PC is replaced only with two shares, and that nothing the thief
writes after the loss changes anything on any PC. How does the fold keep that rule against these
three attacks?

## Considered Options

- Let a take-over's `keep` name any spine event in its own past, and cut the spine back to it.
- Refuse a hand-over to an Authority entry the directory lists as inactive.
- For F3, have the successor's software leave the thief's events out of the take-over's past
  when it drafts.
- For F3, a fold rule: a removal the take-over cuts back over does not count against its writer.

## Decision Outcome

Chosen: the cut back for F2, the fold rule for F3, and a re-anchor for F9. Each was proved in the
executable model first (attack wins with the rules off, then on: puppet 297 of 297 to 0,
successor rotated 297 to 0, lost event 300 to 0) and then in the crates.

- **Cut back (F2).** A take-over's `keep` may be none, an event of `from`, or any spine event in
  the take-over's own past. A `keep` before `from`'s tenure cuts the spine back to it: every
  spine event after it is cut, the removals made after it are undone, and every device that held
  the sequencer role after it is removed, keeping every batch up to `keep`. A device one cut back
  removed stays removed after a later one.
- **A take-over belongs to `from`'s tenure in its own past.** A thief that hands the role to a
  puppet and takes it back cannot keep the puppet's events through the earlier tenure.
- **A removal the take-over cuts does not count against its writer (F3).** The draft-side option
  was rejected: the fold still judges by the take-over's past, an honest member's event built on
  the thief's rotation could not be left out, and the rule would live in each PC's software
  instead of in the fold every PC runs.
- **Re-anchor (F9).** A take-over whose writer is `from` is valid. The writer stays the
  sequencer; its events outside what the take-over keeps, and not built on it, are removed, so a
  lost event that turns up later changes nothing. A cut-back writer that held the role after
  `keep` re-anchors the same way, so a thief that hands the role to the successor's own device
  still loses what it wrote. A re-anchor needs the start of its own tenure in its past.
- **The walk always ends.** A take-over cuts back only across take-overs it saw. Of two
  concurrent take-overs the smaller name still wins, as before.
- **The service.** `execute_attested` refuses with `NotSequencer` a take-over the fold would not
  accept, so the ceremony never writes one that changes nothing (the review's F12).
  `WorkPackService::reanchor` and `WorkPackSync::reanchor` write a re-anchor with `keep` the spine
  tip this PC holds. A successor takes over from the sequencer of its own view.
- **Not taken: refusing a hand-over to an inactive entry.** Entry status changes between
  directory serials and PCs hold different serials, so the fold would depend on the directory a PC
  holds instead of the events, which breaks convergence. The thief can also list the puppet as
  active.

## Consequences

- Good, because a stolen sequencer's acts after the loss are cut on every PC whether it handed the
  role on, took it back, or rotated the successor out first.
- Good, because a restored Authority PC can write again with two shares, without forking its
  history.
- Bad, because the walk is harder to follow. It keeps a holder per spine event and a log it can
  rewind (contract entry 55). Fold cost and memory were not re-measured with the cost harness.
- Bad, because a device a cut rotation had removed comes back, and its later events are not in
  the successor's `order`. The fold then reports `order_invalid` and uses its fallback order. No
  membership changes.
- Bad, because the desktop does not offer it yet. `App::take_over` must take over from the
  sequencer of its own view, and `App` needs a re-anchor command offered when the own-history
  guard refuses the sequencer.
- Kept: a forked honest device's second branch can still be crowded out of the next batch by an
  insider flood. That limit predates this change.

## Confirmation

- Red on c7b8858, green now:
  `uc_13_a_take_over_keeping_the_stolen_pcs_last_event_cuts_its_hand_over_to_a_puppet_and_all_after_it`,
  `uc_13_a_thief_that_rotates_the_successors_device_out_first_cannot_stop_the_take_over` and
  `f9_the_sequencer_re_anchors_with_two_shares_and_every_pc_accepts_it` (kotev-sync), and
  `f9_a_restored_sequencer_whose_last_event_is_lost_everywhere_re_anchors_and_writes_on`
  (kotev-app).
- `fold_scenarios.rs` gains 13 cases, among them
  `f2_a_cut_back_keeps_every_batch_up_to_keep`,
  `f2_a_take_over_belongs_to_the_tenure_of_from_in_its_own_past`,
  `f9_two_re_anchors_from_one_spine_tip_the_smaller_name_wins_and_the_walk_ends` and
  `f9_a_re_anchor_without_its_tenures_start_in_its_past_is_not_valid`.
- `fold_invariants.rs` adds invariant 11: a take-over cuts every spine event after `keep` and
  never removes its writer. The deep run
  (`cargo test --release -p kotev-domain --test fold_invariants -- --ignored`) passes.
- A differential run against the executable model: 63,000 folds, no disagreement.
- 22 mutations, 21 caught; the survivor was an equivalent condition, now deleted. The model, the
  runs and the mutation list are kept locally in `.audit/evidence/succession/`.
