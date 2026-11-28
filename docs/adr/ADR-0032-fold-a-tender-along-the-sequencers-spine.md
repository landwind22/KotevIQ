---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent), under the owner's instruction to follow the specification and the owner's delegated decisions in ADR-0031. The repository owner has not reviewed this record.
---

# Fold a tender along one sequencer's spine, with removal by causal past and a shred only the fold can prove

## Context and Problem Statement

[ADR-0024](ADR-0024-harden-the-event-fold-against-a-modified-client.md) hardened the event fold
with a sequence number per device (rule A), removal by sequence cut-offs (rule B) and limits on
clock values (rule D). An independent review then proved, by running code, two critical and four
high defects: rotating out a PC that ever had one event refused stalled the tender on every PC
with no attacker; one insider could swap or freeze the team's work through parent links it chose;
and whether a shred purged depended on the order events arrived in. The fold had now failed three
reviews, each time because a rule chose between an author's statements by reading data that
author controls. Four candidate designs were written on four models, judged by a fifth, merged,
and attacked three times in an executable model before any code (the working files are kept
outside the repository under `.audit/evidence/fold-redesign/`; the contract itself, with every
reading and deviation the implementation recorded, is [fold-contract.md](../architecture/fold-contract.md)). [ADR-0030](ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md)
built the first unit, names by hash. What rules does the fold follow now?

## Considered Options

- One sequencer per tender whose own chain is the spine; removal by the causal past of a spine
  rotation; the sequencer's explicit order inside each batch; a shred proof only the fold makes.
- A hash chain per device with a fork rule judged by other devices' acknowledgements.
- No order at all: conflicting writes stay visible as contested values.
- Keep ADR-0024 and patch each finding.

## Decision Outcome

Chosen option: one sequencer's spine. The model attacked it with hundreds of thousands of
generated histories; the other shapes fell to attacks the model or the judge found (a fork rule
can be tipped by a silent third device; contested values cannot express the status machine), and
patching ADR-0024 kept the premise that failed.

- **A statement** names its device's previous event (`own_prev`) and up to 64 heads it held
  (`after`), carries its author's device, key and office, a rules version and the sequencer's
  `order`, and has no sequence number and no logical clock. `open` refuses an author the signed
  directory does not list with exactly that device, key and office. Directory entries never change
  once listed. The fold takes no roster.
- **Waiting.** An event waits while anything in its causal past is missing, and for nothing else.
- **The sequencer.** The creation event names it. It passes the role on with `HandOver`. A lost or
  stolen sequencer is replaced only by a `TakeOver { from, keep }` attested by the recovery key
  (ADR-0031): `from`'s events after `keep` are `Removed`. The spine is the sequencer's own chain.
  Only spine events close batches. Every act the specification gives the Authority counts only on
  the spine.
- **Removal.** A device is removed by the first spine rotation that names it and keeps exactly the
  events in that rotation's causal past, refused or applied. Nothing is counted, so nothing stalls.
- **Order.** A spine event lists the events of its batch in apply order; the fold checks the list
  is exactly the batch and topological, else uses a fixed fallback and reports `order_invalid`.
  Events no spine event has seen are provisional.
- **Time.** An event's time is its own claim bounded below by the latest spine event it saw, other
  than the creation, and above by the spine event that closes its batch. A verdict is `Final` in a
  batch and `Provisional` in the tail.
- **Shred.** A retention shred is the sequencer's request, valid in its own past, plus a
  confirmation from another device whose own clock is past the retention date. An early shred is
  attested by the recovery key. `Fold::of` returns a `Shredded` proof that only the fold can make,
  the store purges only with it, and more events never clear it.
- **Reports, which change no verdict:** `forked`, `contested`, `anchor_forked`,
  `succession_conflict`, `spine_cut`, `order_invalid`.
- **Deleted:** sequence numbers, the logical clock and its module, cut-offs, `displaced`,
  `built_on`, the roster and its port, `MAX_CLOCK_AHEAD_MS` and the clock hold in `receive`.

This replaces ADR-0024 rules A, B and D. Rule C was replaced by ADR-0030.

The implementation records twenty readings and deviations from the design. The ones a reader
needs: a take-over's `keep` may be empty, and a take-over never removes the event that began the
old sequencer's tenure or its past; the recovery attestation is a stored flag merged across copies
of one name, set by the envelope from the next unit on; a `ShredConfirmed` applies only to a
closed tender; and a removed device's later events are not judged at all.

## Consequences

- Good, because each of the review's findings F1, F2, F4 and the parent-link half of F7 has a test
  that failed on the old fold and passes on this one, and one property test per invariant passes
  48 seeded cases in every run and 2,000 generated histories in a deep run. 37 deliberate rule
  breaks each turned a test red.
- Bad, because until the next unit reads the recovery attestation in `open`, a lost sequencer PC
  cannot be replaced across PCs and an early shred cannot become final across PCs. The old fold
  let a new Authority PC rotate a lost one out; this one refuses that rotation, because only the
  sequencer may rotate. Do not run a pilot before the next unit lands.
- Bad, because the fold keeps each event's causal past as a bit set, so its memory grows with the
  square of the event count (12.5 MB at 10,000 events).
- Bad, because the design admits what the model could not remove: an author that shows different
  copies to different PCs before they sync can cause honest work on the losing copy to be refused;
  the sequencer chooses the order in every batch; a sequencer fork and two concurrent changes of
  sequencer can change Final verdicts, always reported; whoever can delete from the folder can
  delay finality; a compromised recovery key can take over any tender.
- Open: nobody independent has reviewed this implementation yet. A review is running.

## Confirmation

- `crates/kotev-domain/tests/fold_invariants.rs`: `i1_convergence_holds` to
  `i10_an_attested_take_over_wins_holds`, and `deep_every_invariant_over_many_histories`
  (ignored by default).
- `crates/kotev-domain/tests/fold_scenarios.rs`: the review's findings
  (`f1_rotating_out_a_pc_that_once_had_an_event_refused_keeps_everything_it_wrote`,
  `f2_a_fork_of_one_pcs_history_leaves_no_honest_event_waiting_and_never_silences_the_authority`,
  `f7_a_copy_an_honest_pc_was_made_to_build_on_never_takes_the_originals_place`) and the model's
  hand-built scenarios A to N10 and V1 to V5.
- The order-dependent purge, through the service and the real store:
  `f4_the_real_store_purges_only_on_a_set_every_superset_shreds_so_the_pulls_do_not_matter` in `crates/kotev-store/tests/` and `f4_a_pc_that_stores_the_thiefs_shred_one_pull_before_the_take_over_keeps_the_tender_as_every_pc_does` in `crates/kotev-app/tests/`.

### Tests cited by earlier records that this change replaced

Accepted records are not edited (ADR-0001), so their Confirmation sections still name tests that
no longer exist. These are the tests that now confirm the same rules:

| Earlier record and the test it names | Now confirmed by |
|---|---|
| ADR-0004: `the_fold_does_not_depend_on_arrival_order_or_duplicates`, `two_owners_writing_offline_converge_whichever_arrives_first` | `i1_convergence_holds` |
| ADR-0004: `an_event_waits_until_its_parents_arrive` | `i6_liveness_holds` |
| ADR-0007: `c_19_an_object_name_is_built_only_from_an_identifier` | `c_19_an_object_name_is_built_only_from_identifiers` |
| ADR-0013: `the_first_key_may_come_from_any_active_device_and_a_later_key_only_from_the_authority` | `c_the_first_key_comes_from_the_creator_or_the_authority_and_a_later_key_only_from_the_authority` |
| ADR-0013: `uc_16_a_handover_replays_in_full_in_any_arrival_order`, `uc_16_everything_a_pc_wrote_before_its_removal_stays_applied_and_its_later_event_is_refused` | `i5_removal_keeps_the_past_holds`, `uc_16_a_successor_pc_reads_the_whole_history_and_the_replaced_pc_is_cut_off_from_the_new_epoch` |
| ADR-0024 rule A tests (`a_...`) | `f2_a_fork_of_one_pcs_history_leaves_no_honest_event_waiting_and_never_silences_the_authority`, `i4_no_self_serving_choice_holds` |
| ADR-0024 rule B tests (`b_...`) | `f1_rotating_out_a_pc_that_once_had_an_event_refused_keeps_everything_it_wrote`, `i5_removal_keeps_the_past_holds`, `n6_a_take_over_keeps_what_keep_names_and_removes_the_thiefs_later_rotation` |
| ADR-0024 rule C tests (`c_...`) | the tests ADR-0030 lists |
| ADR-0024 rule D tests (`d_...`) | none: no clock value orders anything, so there is no clock rule to test; `n4_a_sequencer_clock_a_month_ahead_bounds_later_events_below_and_the_creation_bounds_none` |
