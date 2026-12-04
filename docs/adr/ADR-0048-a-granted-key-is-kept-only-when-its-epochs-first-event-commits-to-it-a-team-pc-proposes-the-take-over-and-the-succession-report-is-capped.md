---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# A granted key is kept only when its epoch's first event commits to it, a team PC proposes the take-over, and the succession report is capped

## Context and Problem Statement

[ADR-0031](ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md) sets the owner's
rule: a lost or stolen Authority PC is replaced only with two of the three recovery shares,
nothing the thief writes after the loss changes anything on any PC, no tender is deleted early
without two shares, and a tender is deleted when its retention ends. An independent review of
[ADR-0042](ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)
to [ADR-0045](ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md)
found the fold's own rules sound. It proved by running code that a thief with no share still
breaks the owner's rule one layer out, where key grants and the take-over ceremony meet the fold:

- **K3, high.** Before the team re-pins, the stolen PC is still the Authority in every member's
  directory, so it may grant any epoch. It granted each member a key of its own for epoch 2, with
  no rotation, and deleted the grant files. Each member kept that key. The successor's rotation
  saw epoch 2 as free and named it with a fresh key, which the members never took. The thief read
  everything the team wrote afterwards.
- **B1, B2 and B3, high.** The take-over proposal read `written_at`, which the thief's clock sets.
  A withdrawal the thief back-dated to before the loss was proposed as the event to keep, and
  stood on every PC (B1). A back-dated zero-day withdrawal and retention request were kept, and
  the honest creating PC confirmed the request 91 days later on its own (B3). A back-dated
  rotation to epoch `u32::MAX` was kept, so the successor could neither upload its take-over nor
  rotate again (B2).
- **C1, high.** One fork on the spine and a second root event per device brought back the cost of
  the succession report: 1,005 events folded in about 8 s and 2,005 in about a minute, near cubic,
  with 125,884,767 link visits against invariant 9's bound of 257,280. Nothing enforced the bound
  at run time.
- **P2, medium.** The proposal named an honest PC whose first event came after the loss, so a
  take-over that took the proposal removed it and its work for good.
- **D1 and D2, low to medium.** A PC that re-pinned and one that had not were pinned to two keys.
  After one swap by the thief they replaced each other's directory file on every sync and piled up
  set-aside files (D1). Serial 1's bytes copied under serial 2's name verified under the pinned
  key, so no PC put serial 2 back, and a PC on serial 1 never learned of it (D2).
- **N1 and N2, low.** A colleague who wrote offline and uploaded six hours late moved the clock
  alert's median to minus 184 minutes (N1). A clock three hours ahead on a quiet tender read as
  zero (N2).

[ADR-0046](ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md)
left one case open: the PC that creates a tender can seal a key of its own making to another PC
in its creating push, and that PC keeps it. How do the key handling, the ceremony, the report and
the repair keep the owner's rule?

## Considered Options

- **K3.** Bind each epoch to its key in the signed log and keep a key only when the event that
  started the epoch commits to it; or replace a held key whenever a newer grant arrives; or let
  only the successor's PC grant after a take-over.
- **Where a rotation's commitment travels.** In the `KeyEpochRotated` body, or in the payload of
  the rotation.
- **ADR-0046's open case.** Check that the creation opens with the first key; or put a commitment
  to the first key in the creation's payload.
- **B1, B2, B3 and P2.** Propose from first-held times on the successor's PC; or have a team PC
  that synced before the loss compute the proposal from its own clock; or countersign a proposal
  with a team PC's key in a new signed object. Record when a device was listed per Work Pack at
  each pull, or per device when a directory is adopted. And refuse a `keep` whose state this PC
  cannot seal or rotate on.
- **C1.** Read each change's acceptance from one incremental walk; or cap the report's work and
  name what it did not check; and index the successors of a forked or re-rooted chain.
- **D1 and D2.** Name a directory by key and serial; or accept stored bytes only when they are a
  directory of the named serial under the pinned key; or also leave bytes under a key this PC
  pinned before, or bytes that came back after they were set aside; and name set-aside files by
  their bytes.
- **N1 and N2.** Change the median for an even count; or record every pull's time as presence.

## Decision Outcome

Chosen: a commitment to the key in the payload of the creation and of every rotation, checked
before a key is kept; the proposal on a team PC that synced before the loss, from its own clock,
with a pull first and the successor refusing a state it cannot seal or rotate on; the cap with an
order no writer chooses and the unchecked changes named; the serial check under the pinned key for
directories, with set-aside files named by their bytes; and the even-count median nearer zero.
Each rule that changes what the fold or the key handling accepts was put in the executable model
first, with the attack winning with the rule off and losing with it on.

- **A later key is kept only when the counted rotation commits to it (K3).** The payload of a
  rotation carries `key_commitment`, SHA-256 over a fixed domain, the new epoch and the new key. A
  PC keeps a granted key of a later epoch only when the rotation the fold counts for that epoch
  commits to it, and replaces a held key that the counted rotation does not commit to. A grant of
  an epoch no counted rotation names is checked and left in the folder, not taken. A grant whose
  key does not match is refused `KEY_NOT_COMMITTED` and set aside, and the Authority's PC grants
  the slot again. A rotation is sealed under the epoch it leaves, so a pull takes the new key in a
  second pass, once it holds the rotation. The commitment is in the payload, not in the body,
  because the desktop's tests build `KeyEpochRotated` field by field and another owner edits them.
  In the payload the event's name covers it all the same, and it is left out when absent, so every
  other event keeps its bytes and name. Model (`keys.py`, switch `commit`, 400 seeds): the thief's
  key was kept for the successor's epoch in 35 histories on the folder with the rule off, none
  with it on.
- **The creation commits to the first key (ADR-0046's open case).** The creation's payload carries
  the commitment of the first key, so the creation's name, which is the Work Pack's ID, depends on
  it, and every copy of the creation commits to the one first key. A PC keeps a granted first key
  only when the creation opens with it and commits to it. A check that the creation opens was
  tried first and not kept: the creation's name hashes the plaintext, so its writer can seal a
  second copy under another key, and the AEAD is not key-committing. A copy that opens and commits
  to another key refuses the key. A copy that does not open refuses a grant only when the
  creation's own writer signed it, since only that device can seal the creation; any other grant
  waits as `CREATION_DOES_NOT_OPEN` and is never set aside. The Authority's PC puts back the
  creation it holds when the stored copy does not open with the committed key. The commitment
  hides the key, which is 32 uniformly random bytes, so it needs no nonce; the creation's salt
  already makes each Work Pack's ID unique. Model (`keys.py`, 400 seeds, with the creator's copy
  swapped in at random): a PC kept a first key of the creator's making in 355 histories with no
  rule, in 80 with the check that the creation opens, and in none with the commitment.
- **The successor's recovery takes the same rules (K3).** `WorkPackSync::recover_keys` keeps only
  keys the held events commit to, and pulls until a pull brings no rotation whose key it can take.
- **A team PC proposes the take-over (B1, B3, P2).** `WorkPackSync::take_over_proposal` runs on a
  team PC that synced before the loss, and pulls first. It proposes as `keep` the lost PC's last
  event written before the loss that this PC first held before it, or `ProposedKeep::Unknown` when
  this PC held nothing of the Work Pack before the loss. It removes the lost PC, and lists for the
  person to review every PC but the successor's that this PC first saw in a directory it took at
  or after the loss. A PC records, by device, when it first saw each device in a directory it
  enrolled with or adopted, by its own clock then (`device_listed`, migration 0012). A thief can
  set neither clock. A PC listed between the team PC's last sync and the loss is honest and also
  first seen after the loss, so it goes to the review, never to the removals. A PC that did not see
  the lost PC listed before the loss, such as the successor's, is refused
  `NOT_SYNCED_BEFORE_THE_LOSS`. The countersigned object was not taken: it needs a new object kind,
  which the hosted Work Pack does not store. Recording at each pull, per Work Pack, was tried first
  and not kept: an honest PC listed long before the loss looked new in a Work Pack this PC first
  pulled after it. Model (`proposals.py`, switch `held`, 400 seeds): a thief's event was kept in
  147 histories, an honest PC was proposed in 268 and a puppet was missed in 66 with the rule off;
  none of the three with it on.
- **The successor refuses a state it cannot seal or rotate on (B2).**
  `WorkPackSync::take_over_removing` refuses `TAKE_OVER_UNSEALABLE`, writing nothing, when the
  kept state seals under an epoch this PC holds no key for, or under the last epoch.
- **A kept retention request (B3).** With the proposal from a team PC the thief's back-dated
  request is cut. If the person keeps it anyway, the confirmation rule of ADR-0035 and ADR-0044
  still applies whole: only the creator's PC confirms, counting the organisation's retention from
  when it first held the close. No further rule was added.
- **The succession report is capped in an order no writer chooses (C1).** The successors of a
  forked or re-rooted Authority chain are found by binary search on each of its own chains. The
  report checks attested take-overs first and always, since only the recovery key makes them,
  then the changes of devices the spine did not remove, then the rest, each class in causal order.
  Once the walks of the last two classes reach half the cost invariant 9 allows, counted apart from
  the fold's own work, the changes left are listed in `Reports::succession_unchecked`. `new_since`
  raises the list again when new names join it, and every PC holding the same events computes the
  same cut. A first cap that counted the fold's work and checked in causal order was replaced: a
  flood before a concurrent take-over kept that take-over out of the report. The incremental walk
  was not taken: each change's own past is a different scope, and the report changes no verdict.
  Model (`report_cap.py`): with the cap in name order the flood kept the losing take-over out of
  the report; with the order above it is reported.
- **A directory's bytes are right only when they are a directory of the named serial under the
  pinned key (D2, D1).** Serial 1's bytes under serial 2's name are now set aside and serial 2 put
  back. Any bytes that are not a directory of the named serial under the pinned key are set aside
  and the PC's own directory put back, a directory under another key included. A set-aside file is
  named by its bytes, so the same bytes set aside again, by any PC, leave one file, and two PCs
  never collide on a name. Two first versions were replaced after review. One took a directory
  under a key the PC re-pinned away from as right, but after a theft that key is the thief's. The
  other left a directory under the key its own bytes carry once the folder showed it had been set
  aside before, but that trusts a stranger's key, and the folder's set-aside files are the
  attacker's to plant or delete.
- **D1, admitted until the last PC re-pins.** A re-pinned PC and one not yet re-pinned cannot tell
  each other's key from a stranger's, so they put their own directory back on each sync until both
  have re-pinned. The set-aside files stay at two, and the exchange stops at the re-pin. Ending it
  earlier needs a PC to check the new Authority key without its key holder, for example by an
  attestation of the recovery key, which the ceremony could make.
- **N-19 needs more than half of the devices (N1).** For an even count of devices, the median is
  the middle value nearer zero, and zero when the two lie on either side of it.
- **N2, admitted.** From arrival times alone, a clock hours ahead on a tender whose writers write
  further apart than that is the same as F5's right clock on a PC that was away. F5 must not raise
  N-19, so N2 does not. It is raised once the others write closer together than the clock is off.

## Consequences

- Good, because a stolen Authority PC can no longer leave members holding a key of its own for the
  successor's epoch, and a creating PC can no longer leave a PC with a first key it cannot open the
  tender with.
- Good, because a back-dated event of the thief is never proposed as the event to keep, an honest
  PC listed before the loss is never proposed, and a puppet listed after the loss is always listed
  for review.
- Good, because the review's flood shapes fold in about 0.01 to 0.05 s instead of 8 to 117 s,
  within invariant 9's bound, and no flood keeps a concurrent take-over out of the report.
- Good, because an older directory under a newer name is put right, a directory under a key no PC
  pinned is always repaired, and set-aside files no longer pile up.
- Bad, because a re-pinned PC and one not yet re-pinned keep exchanging the directory on each sync
  until the last one re-pins.
- Bad, because the creation's commitment changes every Work Pack's ID. The desktop's tests pin the
  scripted tender's ID and its interface fixtures; they need the new ID and blessed fixtures.
- Bad, because the proposal now needs a team PC that synced before the loss. The desktop still
  calls `proposed_keep` and `proposed_removals` on the successor's PC; they stay, marked as
  shortcuts, until it takes the proposal from a team PC.
- Bad, because `keep` is the last event the team PC held before the loss, which can be older than
  the lost PC's last event before the loss when the team PC did not pull in between. Acts in
  between are cut. And a puppet is only listed for review: the person removes it.
- Bad, because a pull that brings a rotation folds twice, once for each pass, and a new PC reads
  the listed envelopes once more to find the creation.
- Bad, because on the hosted Work Pack a grant whose key does not match cannot be set aside. The
  PC reports it refused (N-17) and the slot stays filled until the next rotation, or, for epoch 1,
  for good. The server keeps the first copy of the creation, so a creating PC that uploads a copy
  under a key of its own leaves every honest first key waiting there.
- Kept: the succession report can list fewer changes than exist; the rest are named as unchecked.
  N2. A recovery grant of an epoch no held event commits to is not kept; that epoch is still
  skipped by the next rotation.

## Confirmation

- The review's tests, red on 9cdb688 in its own runs and green now, in
  `crates/kotev-sync/tests/review_44.rs`:
  `r44_k3_no_member_keeps_a_key_the_thief_granted_for_a_future_epoch_with_no_rotation`
  (its first step now asserts that no member takes the thief's key),
  `r44_p2_an_honest_pc_whose_first_event_came_after_the_loss_is_not_proposed_for_removal`,
  `r44_b1_a_withdrawal_the_thief_back_dated_is_not_the_keep_the_software_proposes`,
  `r44_b2_a_back_dated_rotation_to_the_last_epoch_does_not_stop_the_ceremony_or_the_next_rotation`,
  `r44_b3_a_back_dated_retention_request_of_the_thief_is_not_confirmed_by_the_creators_pc_after_the_ceremony`
  and `r44_d2_an_older_directory_swapped_in_under_a_newer_name_is_put_right_by_the_pcs_that_hold_the_newer_one`;
  and in `crates/kotev-app/tests/review_44.rs`
  `r44_n1_a_colleague_who_wrote_offline_and_uploaded_hours_later_does_not_raise_n_19_here`. The
  review's ceremony takes the proposal from the bid manager's PC. D1 is pinned as admitted by
  `r44_d1_two_honest_pcs_pinned_to_two_authority_keys_stop_undoing_each_other_once_both_re_pin`,
  and N2 by `n2_admitted_a_clock_hours_ahead_on_a_tender_whose_writers_write_further_apart_raises_no_n_19`.
- New, in `review_44.rs`:
  `a_held_key_the_counted_rotation_does_not_commit_to_is_replaced_by_the_one_it_does`,
  `a_grant_of_a_key_the_counted_rotation_does_not_commit_to_is_refused_and_granted_again`,
  `a_recovery_grant_of_a_key_the_counted_rotation_does_not_commit_to_is_not_kept`,
  `a_first_key_the_creation_does_not_commit_to_is_set_aside_and_granted_again`,
  `a_copy_of_the_creation_sealed_under_another_key_still_commits_to_the_real_first_key`,
  `a_pc_that_did_not_sync_before_the_loss_proposes_no_take_over`,
  `a_pc_listed_before_the_loss_is_not_proposed_by_a_pc_that_first_pulls_the_work_pack_after_it`,
  `a_take_over_that_keeps_a_state_this_pc_cannot_seal_or_rotate_on_is_refused`,
  `a_directory_the_old_authority_key_signed_after_the_re_pin_is_never_kept_or_adopted` and
  `a_directory_under_a_key_no_pc_pinned_is_repaired_whatever_the_folder_says_was_set_aside`; in
  `review_41.rs` `a_take_over_proposal_pulls_first_so_a_puppet_listed_since_the_last_sync_is_in_it`;
  in `crates/kotev-sync/tests/folder.rs` `the_same_bytes_set_aside_twice_leave_one_file`; and in
  `crates/kotev-domain/tests/fold_invariants.rs`
  `i9_a_fork_and_a_second_root_keep_a_hand_over_storm_within_the_cost_bound` (red on 27d40bd:
  2,018,016 link visits for 255 events),
  `a_flood_of_hand_overs_before_a_concurrent_take_over_cannot_keep_it_out_of_the_report` (red on
  the first cap, 2752b6a) and `the_folds_own_work_never_eats_the_succession_reports_budget`; in
  `fold_scenarios.rs` `an_epochs_key_commitment_is_the_applied_rotations_never_a_refused_ones` and
  `a_fork_one_event_after_a_hand_over_is_reported_where_it_is`.
- Cost (release, one fold per process, 27d40bd against the cap of cde4e86 interleaved, three runs
  a side, load 3 to 9 on four cores from other work): the review's fork flood of 1,005 events 7.7
  to 8.4 s and 125,884,767 link visits before, 0.008 to 0.026 s and 142,824 after (bound 257,280);
  of 2,005 events 44 to 117 s and 1,003,519,517 before, 0.020 to 0.048 s and 288,324 after (bound
  513,280); the post-recovery flood of 1,006 events 10.2 to 13.8 s before, 0.013 to 0.050 s after,
  listing 113 of 1,000 conflicts and naming the rest unchecked; the fork-free control 0.003 to
  0.005 s and 8,505 link visits on both sides. Spine, removed events and forks are the same on
  both sides.
- The differential run against the executable model finds no disagreement in 22,500 folds of
  1,500 generated histories. The review's `r44_props` oracle holds in 10,394 folds of 400
  histories. The deep property run (`cargo test --release -p kotev-domain --test fold_invariants
  -- --ignored`) passes.
- Of 27 mutations of the new rules, 25 make a test fail. The first pass left six alive; four
  tests were added for them. Two survive: checking the report's changes in causal order, and
  counting the walks of attested take-overs against the cap. Both are equivalent while attested
  take-overs are checked first and never stopped, since only the order of the other two classes
  differs, and no test yet sets a change of a device the spine did not remove against a flood of
  removed ones.
- The models, runs and scripts are kept locally in `.audit/evidence/wi/`.
