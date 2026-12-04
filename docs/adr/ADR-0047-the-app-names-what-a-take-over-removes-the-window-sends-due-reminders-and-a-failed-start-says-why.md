---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# The app names what a take-over removes and rotates keys, the window sends due reminders, and a failed start says why

## Context and Problem Statement

[ADR-0044](ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)
changed the crates, and the desktop composition root lagged in four places:

- **P1 in the app.** `App::take_over` called `WorkPackSync::take_over`, which names no further
  PC. A puppet member that a thief listed after the loss kept counting on every PC after the
  take-over. ADR-0044 kept `WorkPackSync::take_over` only for this caller.
- **No rotation command.** The replace-the-Authority runbook tells people to rotate each
  tender's key on the new PC and name the removed PCs. The app had no function for it.
- **No sync and no due check while the window is open.** None of the window's commands calls
  `App::sync` or `App::deliver_due`. Since
  [ADR-0045](ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md),
  a headless `--deliver-due` run that finds the window open sends nothing and exits 75. So a
  reminder that came due while the window was open waited for the window to close. If the
  deadline passed first, it was never sent.
- **A second launch said why on stderr only.** With ADR-0045's lock, a second start of the
  window, or a start during a headless run, exits with its reason on stderr. A Windows release
  build does not show stderr.

There were two smaller defects. The doc of `KeyStoreHistory` said that a restore of the data
folder does not roll the own-history record back, which is false on Windows. And
`App::confirm_shred` on a PC that did not create the tender returned a bare `Domain(NotAllowed)`.

An independent review of ADR-0044 suspected two more:

- **Junk Work Pack folders.** `App::sync` pulled and folded every folder named like a Work Pack
  on every sync while that folder held no tender, because only a folder with a tender is
  remembered. Whoever can write to the shared folder could make every sync on every PC slow.
- **macOS Keychain items ignore the data folder.** `KeychainStore` filed each secret under its
  name alone, so two data folders on one Mac shared one store key, one device identity and one
  own-history record, while ADR-0045's lock is per data folder. The Secret Service store files
  its items under the data folder for this reason
  ([ADR-0036](ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md)).

How does the composition root follow ADR-0044 and ADR-0045 in these places?

## Considered Options

- **Take-over.** Keep `WorkPackSync::take_over` and add a second app function that names
  removals; or give `App::take_over` the confirmed list, add `App::proposed_removals`, and delete
  `WorkPackSync::take_over`.
- **Rotation.** An `App::rotate_key` that only delegates; or one that pulls first and uploads at
  once, as the other ceremonies do.
- **The window's sync and due check.** New commands that the interface calls on a timer; a thread
  in the window process that runs the headless run's pass on a timer; or a scheduled task that
  also runs while the window is open.
- **A second launch.** Tauri's official single-instance plugin, which focuses the running window;
  or a native message box with the reason, through `rfd`.
- **Junk folders.** Remember, for each folder that held no tender, the listing it had; keep that
  record in `local.json`; or cap the folders a sync pulls and report the rest.
- **Keychain items.** Put the data folder in each item's account; or in its service name.

## Decision Outcome

- **The take-over names what it removes.** `App::proposed_removals(workpack_id, lost, lost_at)`
  returns `WorkPackService::proposed_removals` with this PC as `me`.
  `App::take_over(workpack_id, keep, removed, shares)` writes the list the person confirmed, with
  `WorkPackSync::take_over_removing`. `WorkPackSync::take_over` is deleted, and its three test
  callers in `kotev-sync` write `take_over_removing` with an empty list. The app does not check
  the list: the person confirms it against the newest directory, and the fold judges it.
- **`App::rotate_key(workpack_id, removed)`.** It pulls the tender, rotates with
  `WorkPackSync::rotate_key`, and uploads the rotation and its grants at once. The pull keeps
  each removed PC's last events, as the crate asks. With the Work Pack folder out of reach the
  rotation is refused, because an offline rotation can cut off what the removed PC uploaded last.
- **The window runs the pass itself.** `reminders::WindowTick` runs one pass, `App::sync` and then
  `App::deliver_due` at the PC's clock, when it starts and every 60 seconds after
  (`WINDOW_TICK`). It runs on a thread of its own with the window's `App`. The headless run uses
  the same pass. The engine marks a send late two minutes after its time, so a compile-time
  assertion keeps the tick under that. `WindowTick::stop` drops the channel the loop waits on,
  so the wait ends at once. Then it joins the pass under way, so a reminder that pass sent is
  recorded before the process exits. The shell starts the tick once the window is built and stops
  it on `RunEvent::Exit`. Every `App` function takes `&self` and is already shared between the
  window's commands (the `Send + Sync` check in `app.rs`), so the pass runs beside them with no
  new lock. Commands that the interface calls were not taken: the pass would depend on the web
  view's timers, which a hidden window may slow down. A scheduled task was not taken: none is
  built, and the open window holds the data folder.
- **A failed start says why in a native message box.** Every failed start, a second launch
  included, shows its reason in a message box as well as on stderr. The box comes from `rfd`
  0.17.2, behind the `shell` feature, with GTK 3 and no XDG portal on Linux. A data folder in use
  reads "KotevIQ is already open on this PC. Use the window that is open. If none is open, a
  reminder run is using KotevIQ's data folder: try again in a minute." The single-instance plugin
  was not taken, for three reasons:
  - On Linux, `tauri-plugin-single-instance` 2.5.5 brings 35 crates, among them zbus 5 and an
    async runtime. cargo-deny then fails on RUSTSEC-2026-0370, 0371 and 0372: `zvariant`,
    `zbus_names` and `zvariant_derive` are unmaintained, merged into zbus 6, with no safe upgrade.
    `deny.toml` refuses every unmaintained crate, so the plugin would need three advisory
    exceptions with VEX statements. On Windows and macOS it brings two crates.
  - It focuses the running window only when a window holds the folder. A start during a headless
    run, and every other failed start, would still say why on stderr only.
  - It acts while Tauri builds the app, so the shell would have to build Tauri before it opens
    the core.

  `rfd` brings one crate on each target and reuses the GTK, objc2 and windows-sys crates Tauri
  already links. cargo-deny passes both ways CI runs it. `rfd` 0.18 needs gtk-rs 0.19, which
  Cargo resolves only by moving Tauri to 2.13, so `rfd` stays on 0.17 until Tauri moves.
- **`ONLY_THE_CREATORS_PC_CONFIRMS`.** On a PC that did not create the tender, `App::confirm_shred`
  turns the service's `NotAllowed` into "only the PC that created the tender confirms its
  deletion". On the creator's PC a `NotAllowed` has other causes, such as a rotation that removed
  that PC, so it passes through unchanged. It stays a `PortError` of kind `Denied`, as
  `REANCHOR_INSTEAD` does. `confirm_shred` is not a window command, so the interface contract
  does not change.
- **A folder without a tender is pulled again only once its listing changes.** For each folder
  whose pull found no tender, the app keeps in memory a digest of the listing it read before that
  pull, and the pin it held then. A sync skips the folder while both are unchanged.
  - The digest holds each object's name, size and modification time, because a file can be
    rewritten under its name, as when a holder puts back an event that was set aside
    (ADR-0042). A digest of each file's content was not taken: it reads every file on every sync,
    which is the cost the record saves.
  - Directories are left out of the digest, because every pull files this PC's directory in the
    folder. A directory changes what a pull finds only once this PC adopts it, and that changes
    the pin.
  - The listing is read before the pull, so an object that arrives during the pull counts as a
    change.
  - Only a pull that returned and read every object it listed records the folder. A pull that
    failed, or left an object waiting because it could not be read, drops any record of the
    folder, so the next sync pulls it again.
  - Keys are the other thing that changes what a pull finds. A key grant opens only in its own
    Work Pack: `grant::signed` refuses a grant whose Work Pack is not the folder's, and the
    signature covers it. So a pull of another folder never brings this folder's keys. A new grant
    in this folder changes its listing, and `App::recover_keys` forgets the folder whose keys it
    took back. It holds the record while it does, so a sync under way cannot record that folder
    as holding no tender afterwards.

  Keeping
  the record in `local.json` was not taken: anyone who can write to the shared folder could grow
  that file past the 1 MiB the app reads, and the app would not start. A cap was not taken: with
  many junk folders, a real new tender would wait many syncs for its turn.
- **Each Keychain item names its data folder.** The account of each item is the secret's name and
  the data folder, as the Secret Service files items under both. The service stays `KotevIQ`, so
  every item stays together in Keychain Access. macOS has not shipped, so no item needs moving.
- **The own-history docs.** `KeyStoreHistory` and `SecretName::OwnHistory` now say that a restore
  of the data folder rolls the record back on Windows, where the DPAPI store writes it as a file
  in that folder. The pull before the first write covers that case
  ([ADR-0043](ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md)).

## Consequences

- Good, because one take-over through the app removes the stolen PC, a puppet member and a puppet
  Authority device, with everything they wrote after the loss, on every PC.
- Good, because the replace-the-Authority runbook runs through the app's own functions to the
  end, the rotation included, and the new key is one the stolen PC never holds.
- Good, because a reminder that comes due while the window is open goes out within a minute and
  on time, and the window's sync status shows real syncs.
- Good, because a person who starts KotevIQ twice, or while a reminder run holds the folder, is
  told why on every platform.
- Good, because a folder that holds no tender costs one pull when the app starts and one each
  time its listing or the pin changes, not one on every sync.
- Good, because two data folders on one Mac no longer share a store key, an identity or an
  own-history record.
- Bad, because after a restart each such folder is pulled once more, and that pull files this
  PC's directory in it. Whoever keeps changing a folder still costs every PC one pull per change.
- Bad, because a folder that holds a file this PC cannot read is pulled on every sync. Whoever
  can make files unreadable in the share can still cost each sync one pull per such folder.
- Bad, because a rewrite to the same size within the file system's timestamp resolution is not
  seen until something else in the folder changes. That resolution is 100 ns on NTFS, and 2
  seconds on FAT.
- Bad, because the Keychain change was type-checked for macOS, not run on a Mac.
- Bad, because the window drops what each pass found: the N-17 and N-19 flags and any failure.
  Nothing in the interface shows them yet (a `shortcut:` in `reminders.rs`).
- Bad, because the window, like the headless run, has no route and no address yet, so it
  escalates each due external reminder to the Authority Desk.
- Bad, because a second launch does not bring the open window to the front. The person has to
  find it.
- Bad, because closing the window waits for the pass under way. On a slow share a sync can take
  seconds.
- Bad, because no test runs the shell's own wiring. The tick, its stop and the message text are
  tested without a window. Starting the tick after the build and stopping it on
  `RunEvent::Exit` are not. The message box was seen once, on a Linux desktop, and not on
  Windows or macOS.
- Kept: a pass whose sync fails still runs the due check. No test makes a sync fail.

## Confirmation

- Red on the commit before each change, green now:
  - `p1_one_take_over_through_the_app_naming_a_puppet_member_and_a_puppet_authority_cuts_all_three_on_every_pc`
    in `apps/desktop/src-tauri/tests/succession.rs`. Before, the puppet member's documents still
    counted on the new PC.
  - `k1_after_a_take_over_cut_the_thiefs_rotation_a_rotation_through_the_app_gives_a_key_the_stolen_pc_cannot_open`
    and `uc_16_a_rotation_through_the_app_pulls_first_so_the_removed_pc_keeps_what_it_wrote_before`.
    Against a `rotate_key` that only delegated, the rotation was not uploaded, and the lost lead's
    last document was cut.
  - `adr_0047_the_window_sends_a_reminder_due_when_it_opens_and_stops_at_once_when_it_closes` and
    `adr_0047_while_the_window_is_open_it_syncs_and_sends_a_reminder_that_comes_due_once_on_time`
    in `tests/reminders.rs`, against a loop that ran no pass.
  - `s1_a_pc_that_did_not_create_the_tender_is_told_only_its_creator_confirms_the_deletion` in
    `tests/shred.rs`. Before, it got `Domain(NotAllowed)`.
  - `s1_the_creators_pc_refused_for_another_reason_is_not_told_that_only_the_creators_pc_confirms`.
    Against the first version of the mapping, which turned every `NotAllowed` into the message,
    the creator's PC, rotated out after it pulled the request, was told that only the creator's
    PC confirms.
  - `shell::tests::adr_0047_a_second_launch_is_told_the_window_is_already_open`. Before, the text
    was "KotevIQ did not start: another KotevIQ process is using this data folder".
  - `a_sync_pulls_a_folder_without_a_tender_again_only_once_its_listing_changes` in
    `tests/work_pack_folder.rs`. Before, the second sync pulled all 200 junk folders again.
  - `a_folder_whose_creation_event_could_not_be_read_is_pulled_again_and_its_tender_appears` and
    `a_folder_whose_damaged_creation_event_is_put_back_whole_yields_its_tender_on_the_next_sync`
    in `tests/work_pack_folder.rs`. Against the first version of the record, which recorded a
    folder after any pull and compared names alone, neither tender appeared.
  - `a_tender_the_new_authority_pc_opened_before_this_pc_re_pinned_appears_once_it_does` in
    `tests/succession.rs` covers the reset on a new pin. It passed when written; a mutation that
    keeps the record across a new pin makes it fail.
  - The take-over tests in `tests/succession.rs` now sync the new PC before it takes the keys back,
    as the window does when it opens. With the record but without the step in `recover_keys`,
    three of them failed: the tender's folder was never pulled again, so no kept event was found.
- The macOS Keychain store has no test here: this machine has no Apple C toolchain, so the crate
  does not build for macOS. The real `secrets.rs` and `keychain.rs` pass clippy with the
  workspace lints for `aarch64-apple-darwin` through a harness crate that includes them, and a
  copy with one type error fails that check.
- In the P1 test the puppet Authority device is a copy of the stolen PC's data folder under an
  identity the thief listed as inactive. That is how a thief with the honest software makes an
  Authority device it listed write.
- The real shell binary, started on a Linux desktop against a scratch data folder that another
  process held locked, showed a message box with the sentence above and wrote no keyring item.
- Of 24 mutations of the new rules, 21 make a test fail. Keeping the record across a new pin
  survived until the re-pin test was added. Three survive:
  - a pass that skips the due check when its sync failed: no test makes a sync fail;
  - keeping an older record after an incomplete pull: that record matches only the folder as an
    earlier complete pull found it without a tender, so it skips the folder only if the folder
    returns to exactly that state, where the skip is still right;
  - recording a folder whose pull failed as unavailable: a pull fails only when it cannot list
    the folder, and the app listed it just before, so only a race reaches that case.
- cargo-deny passes for the desktop targets and for Linux, every feature on.
- The dependency measurements, the cargo-deny logs, the mutation script and its results, and a
  capture of the message box are kept locally in `.audit/evidence/wg/`.
