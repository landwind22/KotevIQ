---
status: accepted
date: 2026-12-03
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# A sync reads what it needs, repairs the folder, and judges clocks by what absence cannot explain

## Context and Problem Statement

The independent review of unit 2b ([ADR-0034](ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md))
proved, by running code, findings that
[ADR-0035](ADR-0035-a-confirming-pc-counts-retention-from-its-own-policy.md) and
[ADR-0041](ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md)
left open:

- **F4, cost.** `WorkPackService::listed`, which every pull runs, walked the own chain of every
  own event twice: quadratic in a PC's own events, about 25 seconds per pull at 16,000.
- **F11, cost.** Every sync read every event of every Work Pack ever held, about nine times per
  pull plus the clock alert and the retention check, and folded each Work Pack three times.
- **F5, the clock alert N-19.** A PC with a right clock that took the others' events three hours
  late raised N-19: delivery delay read as clock error.
- **F6, N-19.** A sequencer clock a month behind raised N-19 nowhere on a day the team also
  wrote, because the median over devices hid the one wrong clock.
- **F7, the folder.** One deleted key grant locked a PC out of a tender for good, with no alert.
- **F8, the folder.** One overwritten event file was never repaired, and raised N-17 on every
  pull, because re-upload put back only names a listing lacked and `put` never overwrites.

The review also suspected five things: unwiped copies of the rebuilt recovery key and its
shares, a removed PC avoiding N-17 by naming a missing event, a deleted or overwritten directory
or recovery grant freezing PCs, `confirm_retention_shred` counting from the first close in store
order, and a race between the desktop app and the headless run on the own-history record.

Every PC syncs every Work Pack every few minutes, and whoever can write to the shared folder can
delete or overwrite any file in it. How does a sync stay cheap, repair what one deletion or one
overwrite breaks, and warn about wrong clocks without crying wolf?

## Considered Options

- **Cost.** Keep the full reads and cache the last listing in memory, or give the store narrow
  reads on indexes so that each step reads only what it needs.
- **N-19.** The review's direction, each device's highest offset and the median over devices;
  that plus an allowance for this PC's own absence; that plus a check on the Authority's clock on
  its own; or a check of each event against the events in its own past.
- **Overwrites.** The PC that holds the right bytes reads the folder to find damage, or the PC
  that fetched the damaged bytes sets them aside, so that the name is missing and the holders'
  existing put-back repairs it.
- **Grants.** Keep each grant's bytes on every PC, or let the PC that may grant an epoch grant
  each missing slot again.

## Decision Outcome

Chosen: narrow reads; the review's N-19 direction with an absence allowance and an Authority
check; set aside by the PC that fetched the bytes; and grants issued again by the PC that may
grant them.

- **F4.** `listed` walks forward from the own-history record through
  `WorkPackStore::next_own_events`, so a pull reads only the own events written since the
  record, none most of the time. Without a record it walks every own event once.
- **F11.** `WorkPackStore` gains `event_ids`, `events_of_type`, `events_of_device`,
  `next_own_events` and `held_since`, each on an index (store migration 0011). A pull compares
  the listing with the names held. It reads every event only when it takes a new one, since
  `receive` folds the whole Work Pack. It folds only when a held section version lacks its file,
  a shred request is held, or a held rotation names a key this PC lacks. `clock_offset` reads the
  events first held in the last week. `confirm_retention_shred` folds only when a retention
  request is held. Each step stays stateless, so a crash or a retry changes nothing.
- **N-19 (F5, F6).** For each other device, among its events this PC first held in the last
  day, its highest offset counts: `written_at` minus this PC's clock when it first held the
  event. An event written after the last time before its arrival that this PC took anything from
  another PC counts as on time. One written before counts only by how much earlier. The median
  over devices flags this PC's own clock. An Authority device whose offset is more than a day
  behind or more than ten minutes ahead raises N-19 on its own, since the sequencer's clock
  bounds every other event's time. `clock_offset` returns a clock that is wrong and behind as
  measured, absence included, and otherwise the offset without the absence. So the shell's
  `clock_looks_wrong` still decides, and nothing in the shell changed.
- **Overwrites (F8).** `Transport::set_aside` takes a name out of the listing while it still
  holds exactly the bytes seen. The folder renames the file to a name that never parses. A PC that
  fetches an envelope no registered device signed for its name (malformed, not canonical,
  another Work Pack, another name, a bad signature) or a section file whose bytes do not hash to
  its name sets the bytes aside. The PCs that hold the right bytes put them back on their next
  pull, through the re-upload that already existed. A push that meets such bytes under its own
  event's name sets them aside and puts its own.
- **Grants (F7).** A PC sets aside a grant in its own slot that it cannot use. The Authority's
  PC, and the creating PC for the first key, grant on every pull each key slot the listing lacks.
  The Authority's PC first sets aside each recovery grant no device of its directory signed,
  because nothing else reads those until the recovery kit is needed. An active PC that lacks the
  key of the tender's epoch, with no grant of it listed, reports `KEY_NOT_GRANTED` as refused,
  so the shell raises N-17.
- **Directories.** Every PC puts back the directory it holds when the name is missing, and sets
  aside and replaces bytes under that name that do not verify under the pinned Authority key.
  A PC behind that serial never sets a directory aside, because a PC not yet re-pinned refuses a
  good directory too.
- **Suspected items.** The key, its shares and the X25519 key derived from it now hold their
  bytes on the heap, so a move copies only a pointer (proved: the bytes had moved). A removed
  device's event that waits is reported as `removed`, so N-17 rises (proved). The retention
  confirmation already counted from the close the fold applied (disproved, guard test). The
  own-history race between two processes is not closable in the crates: see Consequences.
- **Not taken.** A cached listing would skip work only until a file changes without its name
  changing, which is exactly an overwrite. Holders reading the folder for damage would cost
  every PC a read of every object on every pull. A check of each event against its own past
  would catch a sequencer a few hours behind, but needs every linked event's time, and the
  absence allowance already removes the false alarms.

## Consequences

- Good, because a sync that brings nothing new reads names and index entries only. Measured at
  50,000 events in the encrypted store on a shared, loaded four-core test machine: before, each
  of about nine full reads took 1.0 to 3.9 seconds; after, the names took about 0.1 seconds and
  every other read under a millisecond. `listed` at 16,000 own events went from 25.5 seconds to
  0.04 seconds.
- Good, because one deletion or one overwrite now delays the PCs only until a PC that holds the
  right bytes syncs, and a missing grant is reported until the Authority's PC grants it again.
- Good, because N-19 no longer fires on a PC that was off overnight or over a weekend, and does
  fire on every PC when the Authority's clock is far wrong.
- Bad, because the desktop shell must still route `set_aside` to its folder: `SharedFolder`
  wraps `FolderTransport` and gets the default, which keeps damaged bytes. Until it delegates,
  the desktop app reports an overwrite (N-17) but does not repair it. The hosted Work Pack has no
  `set_aside` either; its server stores the first bytes put under a name.
- Bad, because the shell's `App::sync` still folds every Work Pack once per sync to decide
  whether to remember it. Checking only Work Packs it does not remember yet removes that.
- Bad, because every PC reads the directory it holds once per pull, and the Authority's PC reads
  each recovery grant once per pull: one small read per epoch per Work Pack.
- Bad, because `KEY_NOT_GRANTED` can show for one sync when a sync tool delivers a rotation
  before its grant file. An Authority clock up to a day behind is flagged only while it is most
  of the devices that wrote that day, and one that goes far wrong is flagged once its events
  with the right time are more than a day old.
- Bad, because the desktop app and the headless run can still race on the own-history record:
  the OS key store has no compare-and-set, and each process holds its lock only in memory. A
  lost update moves the record back or forgets it until the next pull. Closing it needs a lock
  file or one process per data folder in the shell.
- Kept: a forged directory that is well formed and signed by another key, at a serial no PC
  holds yet, stays refused on the PCs behind it, as a directory from a new Authority key does
  until those PCs are re-pinned.

## Confirmation

- Red before this change, green after (evidence in `.audit/evidence/wc/`, kept locally):
  `f4_listed_costs_time_linear_in_this_pcs_own_events` (kotev-app, timing, ignored);
  `f11_a_sync_that_brings_nothing_new_reads_no_work_pack_in_full` (kotev-sync, nine full
  reads before, none after); `f5_n_19_is_not_raised_on_a_pc_with_a_right_clock_that_takes_events_late`
  and `n_19_one_wrong_clock_cannot_move_the_median_but_the_authoritys_raises_the_alert`
  (kotev-app); `n_17_a_removed_pc_that_names_a_missing_event_is_still_reported` (kotev-app);
  `a_rebuilt_key_and_its_shares_keep_their_bytes_in_one_place_when_moved` (kotev-crypto);
  `f7_one_deleted_key_grant_is_reported_and_granted_again`,
  `f8_one_overwritten_event_file_is_set_aside_and_put_back_whole`,
  `a_deleted_or_overwritten_directory_is_put_back_by_a_pc_that_holds_it` and
  `a_deleted_or_overwritten_recovery_grant_is_granted_again_before_the_kit_is_needed`
  (kotev-sync, `repair.rs`).
- Green before and after, as a guard:
  `a_retention_confirmation_counts_from_the_close_the_fold_applied_not_the_first_one_stored`.
- `f11_each_narrow_read_returns_what_filtering_every_event_returns` (kotev-store) checks each
  narrow read against a full read filtered the same way, and
  `set_aside_takes_a_damaged_file_out_of_the_listing_only_while_it_holds_the_bytes_seen`
  (kotev-sync) the folder's set-aside.
- The review's desktop tests for F5 and F6 fail on the earlier code and pass now, with the
  shell unchanged; `n_19_a_sequencer_clock_a_month_behind_raises_the_clock_alert_on_the_other_pcs`
  and `a_pc_restored_from_a_backup_does_not_fork_its_own_history` still pass.
- `f11_a_sync_of_a_fifty_thousand_event_work_pack_reads_names_not_events` (kotev-store, timing,
  ignored) prints the reads before and after.
- Changed expectations: a push that meets another envelope under its event's name now repairs
  it instead of stopping, a section file overwritten in the folder is put back, and a forged
  grant in a PC's first slot is set aside.
