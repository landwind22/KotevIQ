---
status: accepted
date: 2026-12-03
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# The app takes over from the sequencer it sees, re-anchors with two shares, pulls before its first write and wipes a ceremony's stack

## Context and Problem Statement

[ADR-0041](ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md)
changed the take-over rules in the crates: a take-over's `keep` may be any spine event of its own
past, a removal the take-over cuts does not count against its writer, and a restored sequencer
can re-anchor with a take-over from itself. The desktop app, which runs the ceremonies, did not
follow, and the independent review of unit 2b left two more findings open there:

- `App::take_over` took `from` from its caller, and
  [ADR-0034](ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md) told the
  caller to name the lost PC. After a thief's hand-over to a puppet Authority device, that
  take-over is refused, and the review needed a second one, from the puppet, which kept the
  thief's acts after the loss (finding F2).
- The app had no re-anchor command. `continue_without_own_event` refused the sequencer with a
  plain `NotAllowed`, so a sequencer restored from a backup whose last own event was lost
  everywhere could not write again (F9).
- On Windows the own-history record is a DPAPI blob in the data folder, so a restore of that
  folder brings back an old record. It names an event the restored store holds, the guard has
  nothing to refuse, and the PC forks its own history (F10).
- The review suspected that the ceremonies leave copies of the rebuilt recovery key and of the
  shares on the stack.
- The app could neither take back a tender's keys with the recovery kit nor confirm a new
  Authority key on a team PC, so UC-13 could not run through the app at all.

How does the desktop app follow the new rules and close these findings, with no screen yet?

## Considered Options

- Take-over: the caller names `from`; or the app names the sequencer of this PC's own view.
- Re-anchor: `continue_without_own_event` re-anchors the sequencer by itself; or a separate
  re-anchor command, with a refusal of its own that points to it.
- F10: refuse the first write since the start until a sync has run; or pull once since the start
  before the first write when the Work Pack folder can be reached, the review's direction; or keep
  the Windows record outside the data folder.
- Stack copies: avoid every move of the key in the app; or overwrite the stack below the caller
  once the ceremony returns.

## Decision Outcome

- **Take-over from the sequencer this PC sees.** `App::take_over(workpack_id, keep, shares)`
  names as `from` the sequencer of this PC's own view, with `keep` from `proposed_keep` for the
  lost PC (contract entry 59). One take-over is enough after a hand-over to a puppet and after a
  rotation of this PC out of the tender. Once this PC is the sequencer, a second take-over is
  refused with `ALREADY_THE_SEQUENCER`, because it would cut back the PC's own acts since the
  first. The take-over is uploaded at once.
- **Key recovery and re-pin.** `App::recover_keys(workpack_id, old_directory, old_code, shares)`
  checks the lost PC's last directory against the code of the old Authority key a team PC has
  pinned, then keeps each key whose recovery grant that directory allows. `App::enrol` takes a
  `RePin`, so a team PC confirms the new Authority key with `RePin::Confirmed`.
- **Re-anchor.** `App::reanchor(workpack_id, shares)` writes the take-over from this PC itself
  that keeps the spine tip it holds, and uploads it. `continue_without_own_event` still refuses
  the sequencer, now with `REANCHOR_INSTEAD`, a distinct error the shell can map to the
  re-anchor. A command that re-anchored by itself was not taken: a re-anchor needs two share
  holders, and the person must first check that no copy of the lost event exists.
- **A pull before the first write (F10).** Every write path of `App` (`execute`,
  `publish_version`, the shred requests, `take_over`, `reanchor`) gets its actor from one
  function that pulls the Work Pack once since the app started, when the folder can be reached.
  The pull shows the PC its own later events, so the write builds on them. A pull outside a sync
  round keeps its report, and the next `sync` raises N-17 for what it found
  (`SyncReport::earlier_pulls`). Refusing the first write until a sync was not taken: every PC
  would fail its first write after a start. Moving the Windows record was not taken here: it
  changes the Windows secret store, and a restore of the whole user profile would still bring it
  back.
- **Offline writes stay possible.** With the folder out of reach the PC writes on, except the
  sequencer, which ADR-0034 already holds to a pull since the start. If a restored PC writes
  offline over events it had uploaded, its history forks. Once it syncs, every PC reports the
  fork (`forked`, N-17), both branches count by the usual rules, and the device's owner is asked
  before anyone acts, as for any fork.
- **The ceremony's stack is wiped.** Every ceremony (`take_over`, `reanchor`,
  `request_early_shred`, `recover_keys`) runs through `with_recovery_key`, the only place that
  rebuilds the key. It runs the ceremony in a frame of its own and then overwrites 64 KB of the
  stack below its caller with `zeroize::zeroize_stack`. Without the wipe, a test finds the
  recovery key itself 1.8 KB below the caller after a re-anchor, and 4 to 5.6 KB below it after a
  key recovery that failed with the folder out of reach. Avoiding the moves was not taken: the
  copies are made inside the crates, by the rebuild, where the app cannot reach.
- **No screens.** The runbooks keep these ceremonies as **not available in the app yet** and
  name the new functions.

## Consequences

- Good, because UC-13 now runs through the app's own functions end to end across four PCs, and
  one take-over cuts everything a thief wrote after the kept event, on every PC.
- Good, because a restored sequencer writes again with two shares, and a restored PC that can
  reach the folder no longer forks its own history on Windows.
- Good, because after a ceremony no copy of the recovery key, of its attesting seed or of a share
  is left on the stack where the test can see it.
- Bad, because the first write to each Work Pack after a start waits for a pull. On a slow share
  that can take seconds.
- Bad, because a restored PC that cannot reach the folder still forks its own history on
  Windows. The fork is reported on every PC; nothing is lost.
- Bad, because on Windows a restored sequencer whose last own event was lost everywhere is not
  refused: its record came back with the folder. It writes on its backup. If the lost event turns
  up, every PC reports the sequencer's fork, and verdicts on the losing branch can change. The
  runbook tells the operator to re-anchor when they know an event was lost.
- Bad, because after a re-anchor the fold's `spine_cut` report lists the re-anchor itself and
  every later spine event of the sequencer, though they all count. Each later write of the
  sequencer then raises N-17 on the other PCs. When the lost event turns up, every PC also reports
  the sequencer as `forked`. Both are reports of `kotev-domain`, outside this change, and are
  passed to the crates' owner.
- Bad, because the stack test runs on Linux only, and the scan's own frames overwrite parts of
  the first two kilobytes below the caller. Copies in registers, and heap copies the share
  library makes, are not covered.
- Bad, because `REANCHOR_INSTEAD` still reaches the interface as `Denied`. A code of its own needs
  a change to the interface contract, which comes with the screen.
- Bad, because `recover_keys`, `take_over` and `reanchor` work per tender, so a screen that does
  every tender at once must hold the shares across the calls or ask for them per tender.

## Confirmation

- Red on the commit before each change, green now:
  `uc_13_a_take_over_from_the_sequencer_this_pc_sees_cuts_a_thiefs_hand_over_to_a_puppet_on_every_pc`
  (the old API, used as documented, failed with `NotSequencer`),
  `f9_a_restored_sequencer_whose_last_event_is_lost_everywhere_re_anchors_with_two_shares_and_writes_on`,
  `f10_a_restored_pc_whose_record_came_back_with_its_folder_pulls_before_its_first_write_and_does_not_fork`,
  `f10_the_sequencer_after_a_restart_writes_once_it_has_pulled_and_never_before` and
  `uc_13_and_fr_88_a_ceremony_leaves_no_copy_of_the_recovery_key_or_a_share_on_its_stack`.
- `f10_a_restored_pc_that_cannot_reach_the_folder_still_writes_and_every_pc_reports_the_fork`
  failed until the earlier pulls were carried into the next sync.
- `uc_13_a_thief_that_rotates_the_new_pc_out_first_still_loses_everything_after_the_kept_event`
  passed on the old API too: the crates fixed that rule, and the test keeps the app's path to it.
- 17 deliberate rule breaks in `app.rs`, each caught by a test. The first run left one alive, a
  shred request that skipped the pull; the sequencer test now makes a shred request after a
  restart and catches it. The script and the list are kept locally in `.audit/evidence/wd/`.
