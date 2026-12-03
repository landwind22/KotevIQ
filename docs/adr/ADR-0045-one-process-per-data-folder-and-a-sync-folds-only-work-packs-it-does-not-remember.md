---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# One process per data folder, and a sync folds only the Work Packs it does not remember

## Context and Problem Statement

[ADR-0042](ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md)
left two findings open in the desktop composition root:

- **Sync cost.** After each pull, `App::sync` folded every Work Pack it took part in, only to
  ask whether the fold held a tender, so that it could remember the Work Pack. The answer never
  changes once the Work Pack is remembered. So a sync that brought nothing new still read every
  event of every tender and folded it.
- **Two processes on one data folder.** The window and the headless `--deliver-due` run could
  open the same data folder at once. The own-history record lives in the operating system's
  secret store, which on Windows is a DPAPI-sealed file in the data folder
  ([ADR-0043](ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md)).
  None of these stores has a compare-and-set, and `KeyStoreHistory` serialises its read and
  write only within one process. One process's write could undo the other's: the record moved
  back, or a Work Pack's record was forgotten until the next pull. The first run's store key and `local.json`
  had the same read-then-write race.

[ADR-0029](ADR-0029-store-reminder-rows-and-claim-each-send.md) chose not to use a lock file
for reminders, because the store's own write transaction already serialises the claim of each
send. The own-history record is outside the store, so that argument does not cover it.

How does a sync stop folding what it already knows, and how do two processes stop writing the
record at once?

## Considered Options

- **Sync cost.** Fold only the Work Packs this PC does not remember yet; or ask the store
  whether it holds the creation event (`events_of_type`), an index lookup, for every Work Pack.
- **Two processes.** A compare-and-set in each operating system's key store; a lock held only
  around each write of the record; or one process per data folder, held by an operating system
  advisory lock for the life of the app.
- **The headless run while the window holds the folder.** Exit with success and leave the
  sending to the window; wait for the window to close; or exit at once with a distinct code that
  means try again later.

## Decision Outcome

- **Fold only what is not remembered.** `App::sync` keeps the set of Work Packs it remembered
  before the round and folds, after the pull, only a Work Pack outside that set. A remembered
  Work Pack is never forgotten, so the skipped fold could only have repeated the answer. The
  index lookup was not taken: the fold is exact for a Work Pack seen for the first time, and the
  case is rare.
- **One process per data folder.** `App::open` creates `kotev.lock` in the data folder and takes
  an exclusive lock on it with `File::try_lock` (the standard library, no new dependency), before
  it touches a secret, the store or any other file. The `App` holds the file, declared as its
  last field, so the lock is released only after the store closes. A second process is refused
  with `StartError::DataFolderInUse`, "another KotevIQ process is using this data folder". Any
  other failure to take the lock refuses the start as `DATA_DIR_UNAVAILABLE`: the app does not
  run unguarded. The lock is advisory and per open file: `flock` on Linux and macOS,
  `LockFileEx` on Windows. The operating system releases it when the process ends, so a crash
  never leaves the folder locked, and the file itself stays empty and is never deleted.
  A compare-and-set in the key stores was not taken: DPAPI blobs, the Keychain and the Secret
  Service each need a different one, and the store key and `local.json` would stay unguarded. A
  lock held only around each write of the record was not taken: it guards the record, and
  leaves the store key on a first run and `local.json` unguarded.
- **The headless run exits 75.** The window runs no due check and no sync: none of the seven
  commands it registers calls `App::sync` or `App::deliver_due`. So a `--deliver-due` run that
  finds the folder in use exits with code 75, sysexits' `EX_TEMPFAIL`, without syncing or
  sending, and the scheduled task tries again at its next start. Exiting with success was not taken: it would report a delivery that did not happen.
  Waiting for the window was not taken: a key holder keeps the window open for hours, and the
  scheduled task would hang that long.
- The refusal stays a `StartError`. It never reaches the interface, because the window does not
  open when the core cannot start, so the interface's `ErrorCode` is unchanged.

## Consequences

- Good, because a sync that brings nothing new no longer reads or folds any remembered Work Pack.
  Measured on a Work Pack of 3,000 events in a release build, on a shared four-core machine
  with a load average of 3 to 8: such a sync went from a median of 134 ms to 30 ms, over 15
  syncs in 3 runs of each build, the builds alternating. The saving is one read and one fold of
  each remembered Work Pack on every sync, so it grows with the size of each tender.
- Good, because the own-history record, the store key on a first run and `local.json` each have
  one writer per PC, so a lost update can no longer move the record back.
- Good, because a crashed process holds nothing: the next start opens the folder.
- Bad, because a reminder that comes due while the window is open waits for the first headless
  run after the window closes, and is sent late. The tick cancels a reminder that never went out
  before its deadline, so a window left open past the deadline means that reminder is never
  sent. Closing this needs the window to run the sync and the due check itself, on a timer. No
  scheduled task starts the headless run yet, so no PC is affected today.
- Bad, because a second start of the window, or a start during a headless run, exits without a
  window and gives its reason on stderr only, which a Windows release build does not show. A
  single-instance hand-off to the open window, and a short wait for a headless run to finish,
  are not built.
- Bad, because the lock binds only KotevIQ processes. Another program, or a copy of the data
  folder restored over a running app, is not stopped by it.
- Bad, because on a file system without advisory locks, such as some network shares, the app
  does not start. The data folder is under Local app data, which is a local disk on a supported
  PC.

## Confirmation

- Red before this change, green after:
  `adr_0045_a_second_app_on_one_data_folder_is_refused_until_the_first_closes` (before: the
  second app went on, made a new store key and failed on the store, `Denied`) and
  `adr_0045_another_process_is_refused_while_one_holds_the_data_folder_and_a_crash_frees_it`
  (before: the second process opened the folder). The second test runs the holder in a child
  process, kills it as a crash would, and opens the folder again. It polls for up to ten seconds,
  because Windows may release a dead process's locks a little after it ends. It runs in the Linux
  and Windows CI jobs; so far it has run on Linux only.
- Three mutations of the lock are each caught: taken after the store key, never taken, and
  released at once.
- `a_sync_that_brings_nothing_new_costs_less_than_reading_the_work_pack_once` failed before:
  the sync took 0.81 times as long as `proposed_keep`, which reads the Work Pack twice and folds
  it once (median of 15 syncs, range 0.59 to 1.23). It passes after, at 0.31 (range 0.20 to
  0.43), and fails above 0.5. It is a timing test, so it is ignored and exists only in release
  builds: `cargo test --release -p kotev-desktop --test sync_cost -- --ignored --nocapture`. The
  runs are kept locally in `.audit/evidence/wf/`.
- `adr_0020_a_store_the_stored_key_does_not_open_is_refused_and_left_as_it_was` and
  `a_stored_secret_of_the_wrong_shape_is_refused` opened a second app while the first was open;
  they now close it first.
- The exit code of the headless run is not covered by a test: the run needs the operating
  system's secret store, which the test machines lack, before it reaches the lock.
