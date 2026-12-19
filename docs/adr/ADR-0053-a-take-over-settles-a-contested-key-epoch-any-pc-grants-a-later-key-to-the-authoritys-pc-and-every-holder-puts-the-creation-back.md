---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner asked for the fixes and has not reviewed this record.
---

# A take-over settles a contested key epoch, any PC grants a later key to the Authority's PC, and every holder puts the creation back

## Context and Problem Statement

This record follows
[ADR-0044](ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)
and
[ADR-0048](ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md).
A PC keeps a granted key only when the event that starts the key's epoch commits to it. An
adversarial review of commit 9cb5d88 proved four ways around that rule after the Authority's PC
is lost. Each one ran as a test.

1. **A second rotation on a fork.** The thief holds the stolen Authority PC. It writes a second
   rotation to epoch 2 that forks from the event before the honest rotation, under a name that
   sorts before the honest rotation's name. It also swaps `keys/2-recovery.json` for a grant of
   its own key. The new PC cannot open an event of epoch 2, so its fold picked a branch by the
   smaller name, and `recover_keys` kept the thief's key. With the fork alone, the new PC refused
   the honest key as `KEY_NOT_COMMITTED`.
2. **A deleted recovery grant.** After the loss, someone who can write the shared folder deletes
   `keys/2-recovery.json`. Only the Authority's device granted a later epoch's key, and that
   device is the lost one. Nobody could give the new PC the key of epoch 2.
3. **A resealed creation.** The stolen PC created the tender and is the Authority's. The thief
   seals the creation under a key of its own and swaps that copy in. Only the directory's
   Authority PC put back a creation that does not open, and that PC is the stolen one.
4. **A skipped epoch.** `grant_again` counted the epochs that a PC holds from 1 and stopped at
   the first gap. A rotation skips each epoch that a thief used (ADR-0044). After a skip, a
   deleted grant of the newer key never came back.

Which rotation starts an epoch when two name it? Who may hand a later key to a new Authority PC?
Which PCs repair the creation?

## Considered Options

For a key epoch that two rotations of the sequencer name:

- Keep the pick by name, and prefer the branch whose events the PC can open.
- Let the recovery try each recovery grant and keep the key that opens the most events.
- Keep no key of the epoch until a take-over cuts the fork. The take-over takes the key, on the
  fold that includes it.

For a key that a PC already holds:

- Never replace it.
- Replace it whenever the counted rotation commits to another key, as ADR-0048 does.
- Replace it only when a take-over cut the rotation that it came from.

For a later key that the Authority's PC lacks:

- Only the Authority's device grants a later key, as before.
- Any PC that holds the key grants it to every active device.
- Any PC that holds the key grants it to the Authority's PC alone.

## Decision Outcome

Chosen: the last option of each list. A name decides nothing about a key. Which branch a fold
picks depends on which events a PC holds, and the thief chooses what a new PC holds first. Only the
take-over is attested by two share holders, so only the take-over settles which rotation counts.

- **A PC keeps the key that it holds.** A pull drops a stored key only when the tender is
  shredded. A pull replaces a stored
  key in one case, which ADR-0048 needs: the epoch is not contested, the counted rotation commits
  to another key, and a take-over cut the rotation that the stored key came from
  (`Reports::spine_cut`). Before this record, any fold that counted another rotation replaced the
  key. A thief's fork or a removal that a thief wrote was enough to take the honest key from a team
  PC.
- **An epoch is contested while two rotations of the sequencer name it.** `contested_epochs`
  reads the fold. With no fork of the spine (`Reports::anchor_forked`) nothing is contested. On a
  fork, a rotation stands when the fold applied it. It also stands when it lies on a branch of the
  fork, a device in the Authority role wrote it, and the fold refused it as
  `DomainError::NotSequencer` or removed it. Two standing rotations of one epoch make that epoch
  contested. A rotation that the fold refused for another reason does not count, so a team
  member's rotation contests nothing.
- **A PC with no key of a contested epoch keeps none.** `take_key_grants` and `recover_keys`
  report the grant as `EPOCH_CONTESTED`. The grant stays in the Work Pack and is judged again on
  each pull. It is listed as refused, so N-17 rises. A PC that holds a key of the epoch keeps it.
- **A grant of a contested epoch reads ahead.** The take-over that cuts the fork is sealed under
  the contested epoch, so a PC with no key of that epoch could never read it. `settled` opens the
  listed events that the PC does not hold with the granted key, which stays in memory, and stores
  the events that open (`read_ahead`). An event is named by the hash of what it says and signed
  by its author, so the key that opened it adds no trust. When the stored events then hold a
  take-over that cut the fork, and the rotation that is left commits to the granted key, the PC
  keeps the key.
- **The take-over takes the key of the state that it leaves.** `WorkPackService::take_over`
  drafts the event and folds the stored events with it. It seals the event under the key epoch of
  the tender in that fold, and it refuses with `DomainError::NotSequencer` when that fold does not
  count the take-over. Then it asks the sync round, before anything is stored. The round has three
  places to find the key: the vault, the grant in this PC's own slot, and the recovery grants,
  opened with the recovery key that the two shares rebuilt (`candidate_keys` reads the last
  two). It keeps a key only when the rotation that starts the epoch in that fold commits to it.
  With no such key, or when the epoch is the last one, `take_over_removing` refuses with
  `TAKE_OVER_UNSEALABLE`. It writes no take-over and sends nothing. When the write fails after the round
  kept a key for it, the round removes that key again. The event to keep may be sealed under the
  contested key, so the round first reads ahead with each candidate key.
- **After the take-over, a wrong recovery grant is set aside.** The round sets aside each
  recovery grant of a key that its epoch's start does not commit to. The new PC is now the
  Authority's, so `grant_again` fills that slot on its next pull.
- **Any PC grants a later key to the Authority's PC.** `grant::may_grant` takes a later key from
  the Authority's device, as before. It now also takes one from any active device when the grant is
  sealed to the Authority device's own slot. On the giving side, `grant_held` makes a PC that is
  not the Authority's grant each later key that it holds to the Authority's PC, when the listing
  lacks that slot. It grants to no other device and never to the recovery slot. The first key
  keeps its rules. A PC still keeps a granted key only when its epoch's start commits to it, so a
  team PC can hand the new PC no key but the one that the rotation names.
- **Why the Authority's slot alone.** A team PC may hold an older directory in which a removed PC
  is still active. A grant to every active device would hand that PC the key that the rotation
  kept from it. The Authority's PC makes every later key, so a grant to that PC gives nobody a key
  that they should not hold.
- **The hosted Work Pack keeps its rule**
  ([ADR-0046](ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md)).
  The server stores a later key's grant only from the registry's Authority device, and answers
  403 to a team PC's grant. The team PC lists that grant as refused and goes on with its pull and
  its next push.
- **`grant_again` covers every epoch.** It takes the epochs from the events: epoch 1, and the
  new epoch of each rotation that this PC holds. A skipped epoch no longer ends the list.
- **Every holder puts the creation back.** `keep_creation` runs on every PC. A PC that holds the
  creation and the first key puts its own bytes back when the listed copy differs from them and
  does not open with the first key. A listed copy that opens stays, so two PCs with two sealed
  copies of one creation do not replace each other's copy.

## Consequences

- Good, because a rotation that a thief forks in gives the new PC no key of the thief's, with or
  without a swapped recovery grant. The take-over that the team PC proposes is sealed under the
  honest key, and every team PC follows the new PC's next rotation.
- Good, because a recovery grant deleted from a shared folder no longer costs the new PC a later
  key. A re-pinned team PC grants that key to the new PC on its next sync.
- Good, because any team PC that holds the creation repairs it, and a deleted grant comes back
  after a skipped epoch.
- Good, because a take-over that this PC cannot seal is refused before anything is written.
- Bad, because on the hosted Work Pack a new Authority PC still gets a later key from the
  recovery slot alone, so the second problem stays open there. Until the registry's Authority
  device fills its own slot, each team PC that holds the key lists its refused grant on each pull,
  and N-17 rises on it.
- Bad, because whoever holds the stolen Authority PC can contest an epoch. Until a take-over, a PC
  with no key of that epoch reads nothing sealed under it and raises N-17 on each sync. A PC that
  holds the key is not affected.
- Bad, because `contested_epochs` may count a rotation that could never win: one that a PC which
  once held the Authority role writes on a branch of a fork. No test covers that case, so whether
  a take-over ends that contest is not checked. Such a rotation off the branches of the fork
  contests nothing, and a test covers that.
- Bad, because the fold still refuses one take-over. The thief hands the role to a second PC that
  it listed, and the honest rotation stands on the other branch. The take-over that the team PC
  proposes then keeps an event off that PC's branch, and the fold refuses it as
  `DomainError::NotSequencer`. Keep the event before the fork instead. That drops what the lost PC
  wrote after the fork, the honest rotation included.
- Bad, because a take-over that keeps the event before the fork cuts each rotation of the
  contested epoch, and the new PC then keeps no key of that epoch. A team PC that writes after the
  take-over is uploaded, and before it pulls the take-over, seals the event under that epoch's key.
  The new PC never opens that event. It stores each later event that builds on it, but its fold
  leaves them waiting, so it does not count what the team writes after that. Every team PC counts
  them.
- Bad, because a new PC that syncs while the honest rotation is deleted from the folder takes the
  thief's key from a swapped recovery grant, and keeps it. It cannot seal the take-over that keeps
  the honest state, so the person keeps the event before the fork instead. The new PC then never
  opens what the team sealed under the honest key of that epoch before the loss. It stores what the
  team writes after the ceremony, but its fold leaves each event waiting that builds on one it
  cannot open, so the new Authority PC does not count the team's later work. Every team PC counts
  it.
- Bad, because during a contest a wrong key in the new PC's own slot is not set aside, and any
  active device may now fill that slot. If the recovery grant of the epoch is also wrong or gone,
  the take-over is refused until someone removes the wrong grant from the folder.
- Bad, because the take-over, and a pull during a contest, store events before the PC keeps a key
  of their epoch. A refused take-over leaves those events in the local store. They are events
  that the PC stores anyway once it holds the key.
- Bad, because the take-over keeps only the key of the epoch that it is sealed under. Another
  later key reaches the new PC by a grant on its next pull.
- Bad, because the take-over now lists the Work Pack and reads its own slot's grants, each
  recovery grant of a later epoch, and each listed event that this PC does not hold. With no
  listing it goes on with the keys in its vault.

## Confirmation

- In `crates/kotev-sync/tests/review_53.rs`, red on 9cb5d88 and green now. For the first problem:
  `r53_f1_a_forked_rotation_of_the_thief_is_settled_by_the_take_over_which_takes_the_honest_key`
  (red: the honest key refused as `KEY_NOT_COMMITTED`),
  `r53_f1_the_new_pc_never_keeps_the_key_of_the_thiefs_forked_rotation` (red: the new PC held
  the thief's key),
  `r53_f1_with_no_key_the_surviving_rotation_commits_to_the_take_over_is_refused_and_nothing_is_written`
  (red: the take-over was written),
  `r53_f1_without_the_fork_the_thiefs_recovery_grant_is_refused_then_set_aside_and_granted_again`
  and `r53_f1_the_take_over_keeps_what_the_lost_pc_wrote_under_the_contested_key`.
- For the second problem:
  `r53_f2_a_recovery_grant_deleted_after_the_loss_is_made_up_by_a_team_pcs_grant_to_the_new_pc`,
  `r53_f2_a_pc_that_is_not_the_authoritys_grants_a_later_key_to_the_authoritys_pc_alone` and
  `r53_f2_a_grant_the_work_pack_refuses_to_store_is_reported_and_does_not_stop_the_round`.
- For the third problem: `r53_f3_a_team_pc_puts_back_the_creation_the_stolen_creating_pc_resealed`
  (red: no PC put the creation back). Green on both:
  `r53_f3_two_copies_of_the_creation_that_both_open_are_left_as_they_are`.
- For the fourth problem:
  `r53_f5_a_deleted_grant_is_granted_again_when_the_rotation_skipped_an_epoch` and
  `r53_f5_adr_0048s_refused_grant_is_granted_again_when_the_rotation_skipped_an_epoch`.
- Probes, red on 9cb5d88 because a team PC replaced its honest key with the thief's:
  `r53_probe_puppets_on_the_thiefs_branch_cost_no_pc_its_key_and_give_no_pc_the_thiefs` and
  `r53_probe_a_removal_the_thief_writes_makes_no_pc_give_up_its_key`.
- What does not contest, green on both:
  `r53_f1_a_rotation_from_a_pc_that_never_held_the_sequencer_role_contests_no_epoch`. Written
  with the fix and not run on 9cb5d88:
  `r53_f1_a_members_rotation_on_a_branch_of_a_forked_spine_contests_no_epoch`,
  `r53_f1_a_removed_members_rotation_on_a_branch_of_a_forked_spine_contests_no_epoch` and
  `r53_f1_a_rotation_of_the_authoritys_former_pc_off_the_branches_of_a_fork_contests_no_epoch`.
- The take-over, written with the fix and not run on 9cb5d88:
  `r53_f1_a_take_over_the_store_fails_to_write_leaves_no_key_behind` and
  `r53_f1_a_take_over_that_keeps_the_last_epoch_is_refused_though_the_new_pc_holds_its_key`. The
  puppet probe also checks that a PC with the first key alone cannot read the take-over, and the
  control of the first problem checks that the take-over leaves the right recovery grant in place.
- A PC with no key at all: `r53_f1_a_pc_listed_after_the_ceremony_takes_every_key_and_reads_the_tender`.
  It was red on the first form of this change, in which a grant of a contested epoch did not
  read ahead.
- The open limits are pinned:
  `r53_probe_after_a_hand_over_to_the_thiefs_second_pc_the_new_pc_keeps_no_key_of_the_thiefs`,
  `r53_limit_a_new_pc_that_took_the_thiefs_key_while_the_honest_rotation_was_deleted_seals_no_take_over_under_it`,
  `r53_limit_what_a_team_pc_seals_under_a_cut_epoch_before_it_pulls_the_take_over_waits_on_the_new_pc`,
  and on the server
  `adr_0053_the_server_still_refuses_a_team_pcs_grant_of_a_later_key_to_the_authoritys_slot`.
- The rule of `grant::may_grant`:
  `adr_0053_a_later_key_goes_from_any_active_pc_to_the_authoritys_own_slot_and_to_no_other`.
- One test of ADR-0048 changed, with its assertions kept:
  `a_held_key_the_counted_rotation_does_not_commit_to_is_replaced_by_the_one_it_does`. A team PC
  now grants the key that the thief planted to the new PC's slot, and a rotation skips an epoch
  that a listed grant uses. The thief in that test therefore deletes the grants a second time.
- Each rule was broken on purpose, one mutant at a time, and the tests of `review_53.rs`,
  `review_44.rs` and `key_management.rs` were run on each mutant. For `grant::may_grant` the
  crypto unit tests and `hardening.rs` ran too. Of 36 mutants, 25 went red on the first run and
  11 survived. Seven of the 11 now go red on a test written for them:
  - a PC that is neither the creator's nor the Authority's grants the first key:
    `r53_f2_a_pc_that_is_not_the_authoritys_grants_a_later_key_to_the_authoritys_pc_alone`.
  - a rotation refused as not from the sequencer stands off the branches of a fork:
    `r53_f1_a_rotation_of_the_authoritys_former_pc_off_the_branches_of_a_fork_contests_no_epoch`.
  - a removed rotation stands whatever its writer's office:
    `r53_f1_a_removed_members_rotation_on_a_branch_of_a_forked_spine_contests_no_epoch`.
  - a take-over that leaves the last epoch is written:
    `r53_f1_a_take_over_that_keeps_the_last_epoch_is_refused_though_the_new_pc_holds_its_key`.
  - a key kept for a take-over that the store then fails to write stays:
    `r53_f1_a_take_over_the_store_fails_to_write_leaves_no_key_behind`.
  - the take-over sets aside a recovery grant of the right key too:
    `r53_f1_control_without_the_thiefs_event_the_ceremony_recovers_both_keys_and_rotates`.
  - the take-over is sealed under the epoch that the fold before it gives:
    `r53_probe_puppets_on_the_thiefs_branch_cost_no_pc_its_key_and_give_no_pc_the_thiefs`.
- A 37th mutant takes away both guards of a held key at once, the contest guard and the guard
  that only a take-over's cut lets a key go. It goes red on four tests, the three probes and
  `r53_limit_what_a_team_pc_seals_under_a_cut_epoch_before_it_pulls_the_take_over_waits_on_the_new_pc`.
- Four mutants survive. No test could build a state in which they change what a PC does:
  - Without the guard that only a take-over's cut lets a held key go. A held key's rotation stops
    counting only when a fork or a take-over cuts it. While the fork stands, both rotations stand,
    so the epoch is contested and the contest guard keeps the key first. The guard stays as a
    second line, because the first form of `contested_epochs` missed one fork.
  - Without the contest guard for a held key. A held key is then replaced only when a take-over
    cut its rotation. The take-over hook judges the contest on the fold with the take-over, and
    each take-over in these tests passes it, so a fork that a take-over cuts leaves no contest.
    The guard matters only for a fork that a take-over does not cut, such as one that a PC which
    handed on the Authority role writes on its own old chain. No test builds that fork.
  - `settled` keeping a key that the surviving rotation does not commit to. Before the read-ahead
    the epoch was contested, and only a take-over cuts a fork. The read-ahead stores the take-over
    only when the granted key opens it, and the take-over hook seals only under a key that the
    surviving rotation commits to. So a key that opens the take-over is that key.
  - The take-over hook judging a held first key like a later one. The PC checked that key against
    the creation when it took it, and the fold commits epoch 1 to the creation's key. The two
    differ only when two rotations that name epoch 1 stand in the fold with the take-over, which
    again needs a fork that the take-over does not cut. The mutant would then refuse the
    take-over, not write it.
- The red and green output, and the script that broke each rule, are kept locally in
  `.audit/evidence/wm/`.
