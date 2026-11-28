---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent), carrying out the owner's delegated decisions in ADR-0031. The repository owner has not reviewed this record.
---

# Attest take-overs and early deletions with the recovery key, and finish the parts the new fold needs before a pilot

## Context and Problem Statement

The new fold ([ADR-0032](ADR-0032-fold-a-tender-along-the-sequencers-spine.md),
[ADR-0033](ADR-0033-rules-decided-while-fixing-the-review-of-the-new-fold.md)) accepts a
take-over of the Authority role, and an early deletion, only when the organisation's recovery key
attests it ([ADR-0031](ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md)). But
the envelope did not read any attestation, so a lost Authority PC could not be replaced and a
tender could not be deleted early across PCs. Other parts the design needs were missing too:
objects deleted from the shared folder stayed deleted, a PC restored from a backup could fork its
own history, a PC could confirm a retention shred by a date the requester wrote, and no PC warned
about a wrong clock. An automated security review had flagged the confirmation. How are these
built?

## Decision Outcome

- **The attestation** is an Ed25519 signature over `Framed("KotevIQ/recovery-attestation/v1",
  [event name])` by a key derived from the recovery key (its seed is SHA-256 of
  `Framed("KotevIQ/recovery-key/attesting/v1", [recovery key])`). It is made during the ceremony on
  the PC that writes the event, from two shares that `RecoveryKey::recover_listed` checks against
  the public key the directory lists, and the rebuilt key is wiped when the call ends.
- **It travels inside the author's envelope**, under the author's signature, so honest software
  never makes a later attested copy of a name a PC already holds. `envelope::open` checks it
  against the directory's recovery public key; a forged or missing attestation opens the event as
  unattested, which the fold then refuses for a take-over or an early deletion.
- **The recovery key never changes.** The signed directory lists its public half, now
  `{agreement, attesting}`. `adopt`, enrolling again and a confirmed re-pin all refuse a directory
  that changes it, so a thief holding the Authority's PC and its directory-signing key cannot
  list a kit of its own and attest its own take-over. Directories signed before this change no
  longer parse; nothing has been released.
- **The ceremony** is `App::take_over(from, keep, shares)` (the software proposes `keep` as the
  old PC's last event before the loss time the person gives), `App::request_early_shred(shares)`,
  and, for a trusted move, `App::hand_over(to)` with no ceremony. A take-over removes the old PC;
  the successor then rotates the tender key.
- **Re-upload.** After each listing, a pull puts back every event and section file this PC holds
  that the listing lacks, as the exact bytes it holds.
- **Own history.** The OS key store records this PC's last own event that a listing showed as
  uploaded. A write is refused while the store lacks it or while this PC's own last event waits;
  the sequencer also must have pulled once since it started, even offline. A non-sequencer may
  continue without a lost event after a warning; the fork is reported.
- **The confirmation rule.** The store records when this PC first held each event. A PC confirms a
  retention shred only after a pull, and only when its own clock is past retention counted from
  when it first held the close, and past the close's own retention date. `App::sync` and the
  headless reminder run write a confirmation that has come due.
- **N-19** is raised when the median, over the other PCs that wrote in the last day, of how far
  each one's latest event claims to be from this PC's clock when it arrived lies outside minus 60
  to plus 10 minutes. It never blocks a write. **N-17** now also counts a removed PC's later
  events and new fold reports.

## Consequences

- Good, because a lost Authority PC is replaced with two shares and the thief's later events
  change nothing on any PC; an early deletion with two shares purges on every PC and without them
  purges nowhere; a deleted object comes back; a restored PC does not fork; a back-dated close does
  not get an honest PC's confirmation. Each has a test that failed on the code before this change,
  and 37 deliberate rule breaks each turned a test red.
- Bad, because the recovery kit cannot be changed. If a share is exposed or a holder leaves, the
  organisation cannot revoke it. Allowing a change attested by the current kit would keep a thief
  out and is the intended next step.
- Bad, because the sequencer's PC cannot write after a restart until it has pulled, so the
  Authority cannot work offline right after starting the app.
- Bad, because on Windows the own-history record lives in the data folder as a DPAPI blob, so
  restoring the whole folder from a backup also rolls the record back, and the restored PC can
  fork its own history; every PC reports the fork.
- Bad, because the host can see that an envelope carries an attestation, though nothing of the
  event.
- Bad, because N-19 follows a median over PCs: one wrong clock raises it on other PCs only when
  that PC is at least half of the PCs that wrote in the last day.
- Open: nobody independent has reviewed this change yet. A review is running.

## Confirmation

- `uc_13_a_lost_sequencer_is_replaced_with_two_shares_and_the_thiefs_later_events_change_nothing_on_any_pc`
  in `crates/kotev-sync/tests/`.
- `a_back_dated_close_by_the_sequencer_does_not_get_this_pcs_confirmation`.
- `fr_88_an_early_shred_with_two_shares_purges_on_every_pc_and_one_without_them_purges_nowhere`
  and `fr_88_an_attestation_verifies_only_under_its_own_kit_and_only_for_its_own_event`.
- `uc_13_no_directory_after_the_pin_changes_the_recovery_key_even_under_the_pinned_key`.
- `an_object_deleted_from_the_folder_comes_back_at_the_next_sync_of_any_pc_that_holds_it`.
- `a_pc_restored_from_a_backup_does_not_fork_its_own_history`.
- `n_19_a_sequencer_clock_a_month_behind_raises_the_clock_alert_on_the_other_pcs`.
