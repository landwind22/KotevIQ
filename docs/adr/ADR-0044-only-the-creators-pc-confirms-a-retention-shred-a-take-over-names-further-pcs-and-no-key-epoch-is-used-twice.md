---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# Only the creator's PC confirms a retention shred, a take-over names further PCs, and no key epoch is used twice

## Context and Problem Statement

[ADR-0041](ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md)
lets a new Authority PC take over a tender from a stolen one, cutting back to the stolen PC's
last event before the loss. The owner's rule
([ADR-0031](ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md)) is that a lost
or stolen Authority PC is replaced only with two of the three recovery shares, that nothing the
thief writes after the loss changes anything on any PC, and that no tender is deleted early
without two shares. An independent review of ADR-0041 proved, by running code, that a thief with
no share still breaks that rule:

- **S1, critical.** The stolen PC still holds the pinned Authority key, so it lists a puppet PC
  in a directory it signs. It closes the tender with zero days of retention and asks for the
  retention shred; the puppet confirms. The fold judged the request and the confirmation in their
  own pasts, where the thief is still the sequencer, so every PC purged the tender, before the
  take-over or after it.
- **K1, high.** The take-over cut the thief's key rotation, so the tender's key epoch went back,
  and the successor's own rotation named the same epoch again. Every PC already held the thief's
  key for that epoch and kept it, so the thief read everything the team wrote afterwards.
- **C1, high.** The fold's `succession_conflict` report walked the spine once for every change
  of sequencer the take-over cut: a thief's ping-pong of 1,001 hand-overs made every fold on
  every PC take 11 to 13 seconds. Hand-overs that never reach the spine slowed every fold with no
  take-over and no share.
- **P1, high.** A puppet listed as a member never holds the sequencer role, so no take-over
  removed it, and its documents written after the loss counted on every PC.
- **H1, low.** By handing the role to another Authority device, the thief chooses which device
  the take-over removes.

The review also suspected that an epoch used only by key grants (K2) is reused the same way. A
desktop owner porting the re-anchor found two report defects: `spine_cut` listed the re-anchor
and every later spine event, and the re-anchor's lost event turning up reported the sequencer as
forked. How does the fold keep the owner's rule against these attacks?

## Considered Options

- S1: count a retention confirmation only from a key the tender's creation names.
- S1: require the recovery attestation for a retention shred whose writer is not the sequencer
  of the whole set.
- S1: count a retention confirmation only from the device that wrote the tender's creation.
- K1: let a rotation skip epochs and never name an epoch any held event, key grant or vault key
  uses; or replace a held key when a newer grant arrives.
- P1 and H1: a take-over names further devices to remove with the same cut, keeping the
  automatic removal of every device that held the role after `keep`; or remove only the named
  devices.
- C1: skip changes an accepted change saw, skip the report when no take-over and no fork are
  held, search a device's own chain instead of scanning it, and count walk work.

## Decision Outcome

Chosen: the creator's device for S1, named devices with the automatic removal kept for P1,
no reused epoch for K1, and the four cost changes for C1. Each rule was proved in the executable
model first, with the attack winning with the rule off and losing with it on, then in the crates.

- **Only the creator's PC confirms a retention shred (S1).** A thief holding the directory key
  can list a puppet under any key: a new one, or a key the creation names, listed inactive beside
  the honest PC, because the directory refuses only two active entries for one key and `open`
  does not read the status. So a key rule fails, and the attestation rule leaves the window
  before the take-over open and makes the shred depend on later events. The creation is fixed
  before the loss and names one device the thief cannot add: its writer. A retention confirmation
  now counts only from that device, and only when it never held the sequencer role on the
  request's spine, since the stolen PC may have written the creation. The rule reads only the
  request's and the confirmation's own pasts, so the shred stays monotone. Model: 197 of 197
  histories shredded in the window before the take-over and 189 of 189 after it without the
  rule, none with it.
- **A take-over names further PCs (P1).** `TakeOver` gains `removed`. Each PC it names leaves
  with the same cut and keeps what `from` keeps. The successor's software proposes the lost PC and
  every PC whose first event came after the loss
  (`WorkPackService::proposed_removals`), and the person confirms the list. Model: a puppet
  member's document after the loss stood in 74 of 193 histories without the rule, none with it.
- **H1 stays, admitted.** Removing only the named devices would close it, but a successor that
  failed to name a puppet Authority would keep the puppet's documents, and the desktop names
  nobody yet. The directory lists one active Authority, so any other Authority entry is a retired
  PC or the successor's own PC, which re-anchors instead. Model: the honest device the thief
  handed the role to lost its work in 121 of 133 histories, every rule on.
- **No key epoch is used twice (K1, K2).** A rotation names an epoch above the tender's, may skip
  epochs, and is refused `WrongKeyEpoch` when a rotation in its own past, removed or refused,
  named that epoch. `WorkPackSync::rotate_key` takes the first epoch above the tender's that no
  held event, no key grant in the folder and no key in the PC's vault uses, and always makes a
  fresh key for it. Replacing a held key on a newer grant was not taken: a PC cannot tell the
  thief's grant from the successor's. Model: the successor's rotation reused the cut epoch in 197
  of 197 histories without the rule, none with it.
- **Cheaper reports (C1).** `succession_conflict` skips a change an accepted change saw, which
  `spine_cut` already lists; with no attested take-over and no fork held it walks nothing, which
  the model's full report checks in the differential run; its other walks are not cached;
  `successors` searches a device's own chain; and `link_visits` counts walk work.
- **The report defects.** `spine_cut` lists neither a take-over nor what is built on it, and
  `forked` reads only events that are not removed.

## Consequences

- Good, because a stolen Authority PC with puppets it lists can no longer delete a tender, read
  what the team writes after the successor's rotation, slow every fold, or keep a puppet member's
  work, without two shares.
- Good, because the fold of the review's 1,001 hand-over ping-pong takes 0.03 s instead of 20 s,
  and the off-spine flood 0.013 s instead of 109 s (release, median of five interleaved runs on a
  loaded machine).
- Bad, because deletion after retention now needs the PC that created the tender. If that PC is
  gone, or it held the sequencer role, the tender is deleted only with the early-deletion
  ceremony and two shares.
- Bad, because the desktop does not pass the proposed removals yet: `App::take_over` calls
  `WorkPackSync::take_over`, which names nobody. It should call `take_over_removing` with the
  list from `proposed_removals`, after the person confirms it.
- Bad, because a puppet's back-dated events escape the proposal, and whoever can write to the
  folder can make the next rotation skip epochs, one grant file each.
- Kept: with an attested take-over held, each change of sequencer no accepted change saw still
  costs one walk of the report, so a removed thief's hand-overs written without the take-over
  cost one walk each. H1, and the suspected fork before `keep`, which makes the default ceremony
  refuse and the person keep an earlier event.

## Confirmation

- Red on a2dcbac, green now, in `crates/kotev-domain/tests/review_41.rs`:
  `s1_a_puppets_confirmation_of_the_thiefs_zero_day_shred_purges_nothing_after_the_take_over`,
  `p1_a_take_over_removes_the_puppet_member_it_names_with_everything_it_wrote_after_the_loss` and
  `k1_a_rotation_never_names_the_epoch_of_a_rotation_the_take_over_cut`; and in
  `crates/kotev-sync/tests/review_41.rs`:
  `s1_a_thiefs_zero_day_shred_confirmed_by_a_puppet_it_listed_purges_no_pc`,
  `p1_a_take_over_removes_the_puppet_member_its_software_proposed_with_its_document` and
  `k1_after_a_take_over_cut_the_thiefs_rotation_the_successors_rotation_skips_its_epoch`.
- New: `s1_a_puppets_confirmation_of_the_thiefs_zero_day_shred_purges_nothing_before_the_take_over`,
  `p1_a_cut_back_removes_the_puppet_member_it_names_as_well`,
  `p1_an_honest_take_over_orders_its_batch_without_the_devices_it_names`,
  `k2_a_rotation_skips_an_epoch_that_only_key_grants_or_this_pcs_vault_used`,
  `s1_only_the_pc_that_created_the_tender_writes_a_retention_confirmation`, and in
  `fold_scenarios.rs`
  `s1_a_creator_that_held_the_sequencer_role_on_the_requests_spine_never_confirms`,
  `a_re_anchor_reports_neither_itself_as_cut_nor_its_lost_event_as_a_fork` and
  `c1_a_change_of_sequencer_an_accepted_change_saw_is_no_succession_conflict`.
- `h1_admitted_a_cut_back_removes_an_authority_device_the_thief_handed_the_role_to` pins H1.
- The deep property run (`cargo test --release -p kotev-domain --test fold_invariants --
  --ignored`) passes. The differential run against the executable model finds no disagreement in
  45,000 folds of 3,000 generated histories. Of 21 mutations of the new rules 20 make a test fail;
  the survivor sends a re-anchored device to the full scan in `successors`, which no test or
  generated history reaches, and stays because it keeps the search exact without a causal
  argument. The model's nine mutations are all caught. The model, the runs and the mutation
  lists are kept locally in `.audit/evidence/we/`.
