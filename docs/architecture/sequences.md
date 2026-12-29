# Sequences

This page shows who calls whom, in order, for the operations that decide whether KotevIQ is safe
and whether every PC agrees. Under each diagram is its trace: the code, the decision records, the
tests that hold it and the runbook a person follows. It describes the tree on 2026-12-24.

The Operations screen calls the ceremony functions. The Alerts screen saves reminder routes and
each holder's alert addresses. The Authority switches SMS on from Alerts
(`fr_32_the_authority_switches_sms_on_for_the_last_72_hours`). A saved Android
gateway carries a due SMS
(`route_a_a_due_sms_leaves_through_the_saved_android_gateway`). A saved USB modem
port carries a due SMS
(`route_b_a_due_sms_leaves_through_the_saved_modem_port`). A Bid Manager PC does
not send a due email at its scheduled time
(`standby_a_bid_manager_pc_does_not_send_a_due_email_at_its_scheduled_time`). The
Authority names a second PC as the standby sender
(`standby_the_authority_names_a_second_pc`). The named PC sends a due external
reminder 15 minutes after its time when the Authority PC made no attempt
(`standby_the_named_pc_sends_a_due_email_after_15_minutes_with_no_authority_attempt`).
The named PC stays silent when the Authority already tried
(`standby_the_named_pc_does_not_send_after_15_minutes_when_the_authority_already_tried`,
`standby_a_failed_authority_attempt_stops_the_named_pc`).
On the production pass the named PC sends with the routes and addresses the
Authority sealed to it
(`standby_the_named_pc_sends_a_due_push_on_the_production_pass_after_15_minutes`).
The tests still call the same functions across four or five PCs.

[Flows](flows.md) shows what happens to one event, one key and one tender.
[System context](context.md) names the parties.

## Start the window

```mermaid
sequenceDiagram
    actor holder as Key holder
    participant shell as Shell
    participant os as OS secret store
    participant app as App
    participant db as kotev.db
    participant tick as WindowTick

    holder->>shell: start KotevIQ
    shell->>os: is there a secret store?
    opt there is none
        shell-->>holder: message box, exit with failure
    end
    shell->>shell: read settings.json, or write it on a first run
    shell->>app: App::open
    app->>app: take the lock on kotev.lock
    opt another process holds it
        app-->>shell: DataFolderInUse
        shell-->>holder: KotevIQ is already open on this PC
    end
    app->>os: load the store key and the device identity, or make them on a first run
    app->>db: open with the store key
    app-->>shell: the core
    shell->>shell: build the window
    shell->>tick: start one pass now, then one 60 seconds after each
```

- **Code:** `run` and `start` in `apps/desktop/src-tauri/src/shell.rs`, `App::open` in
  `apps/desktop/src-tauri/src/app.rs`.
- **Decisions:** [ADR-0020](../adr/ADR-0020-protect-local-secrets-with-the-os-data-protection-apis.md),
  [ADR-0036](../adr/ADR-0036-run-the-desktop-app-on-linux-with-the-secret-service.md),
  [ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md),
  [ADR-0047](../adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md).
- **Held by:** `adr_0020_without_an_os_secret_store_the_app_refuses_to_start_and_writes_nothing`,
  `adr_0020_the_first_run_makes_both_secrets_and_a_restart_loads_the_same_ones`,
  `adr_0020_a_store_the_stored_key_does_not_open_is_refused_and_left_as_it_was`,
  `adr_0045_a_second_app_on_one_data_folder_is_refused_until_the_first_closes`,
  `adr_0045_another_process_is_refused_while_one_holds_the_data_folder_and_a_crash_frees_it`.
- **Runbook:** [how to run the desktop app on Linux](../runbooks/run-the-desktop-app-on-linux.md).

## Read through the window

The window registers the commands in `apps/desktop/src-tauri/build.rs`. Read commands return a
view. Write commands, including the ceremonies on Operations, go through `App` and can write a
tender event.

```mermaid
sequenceDiagram
    participant ui as Interface
    participant hook as Isolation hook
    participant tauri as Tauri
    participant app as App
    participant db as kotev.db

    ui->>hook: authority_desk with a tender ID
    hook->>hook: is the argument 64 hex digits and nothing else?
    hook->>tauri: the message, or a command that does not exist
    tauri->>tauri: does the main window's capability grant it?
    tauri->>app: App::authority_desk, on a blocking thread
    app->>db: read the tender's events and fold them
    app-->>ui: a view of display strings and identifiers, never a path
    Note over ui,app: A failure crosses as a code and a fixed sentence
```

- **Code:** `apps/desktop/isolation/index.js`, `apps/desktop/src-tauri/capabilities/main.json`,
  `apps/desktop/src-tauri/src/shell.rs`, `apps/desktop/src-tauri/src/views.rs`,
  `apps/desktop/src-tauri/src/error.rs`.
- **Decisions:** [ADR-0023](../adr/ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md),
  [ADR-0038](../adr/ADR-0038-show-the-cores-verdict-in-the-workspace-and-close-the-design-review.md).
- **Held by:** `apps/desktop/src-tauri/tests/contract.rs`, which checks every reply against the
  JSON fixtures in `apps/desktop/src/bindings/fixtures` that the interface's tests also read.

## Write an event

```mermaid
sequenceDiagram
    participant caller as Caller
    participant app as App
    participant sync as WorkPackSync
    participant service as WorkPackService
    participant db as kotev.db
    participant host as Work Pack

    caller->>app: App::execute with a Work Pack ID and an event body
    opt this Work Pack has not been pulled since the app started
        app->>sync: pull
        sync->>host: list and fetch
        Note over app,host: With the Work Pack out of reach the pull is skipped. Only the sequencer's PC then refuses to write
    end
    app->>service: execute as this PC's key holder
    service->>db: read the events
    service->>service: fold them, and check that this PC holds its own last event that a listing showed
    service->>service: draft the event against the fold and name it by its hash
    alt the domain refuses it
        service-->>caller: the refusal, and nothing is written
    else allowed
        service->>service: fold again with the new event
        service->>db: one transaction with the event, an outbox row, the read models and an audit entry
        service-->>caller: the event ID
    end
    Note over app,host: The next pass pushes the outbox. A ceremony pushes at once
```

Today the caller is a test or another `App` function. No screen writes yet.

The check of the PC's own history is what stops a PC restored from a backup from forking. The
record of the last own event a listing showed is kept in the OS secret store, so a restore of the
data folder does not roll it back, and the write is refused with `OwnHistoryBehind` even offline.
The window's first pass has usually pulled each Work Pack before any write.

- **Code:** `App::execute` and `actor_after_first_pull` in `apps/desktop/src-tauri/src/app.rs`,
  `WorkPackService::execute` in `crates/kotev-app/src/service.rs`, `WorkPackStore::commit`.
- **Decisions:** [ADR-0004](../adr/ADR-0004-tender-state-is-a-fold-of-its-events.md),
  [ADR-0005](../adr/ADR-0005-synchronous-ports-and-use-cases.md),
  [ADR-0043](../adr/ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md).
- **Held by:** `a_command_commits_its_event_outbox_row_read_model_and_audit_entry_together`,
  `a_failed_commit_leaves_nothing_behind_and_the_retry_succeeds`,
  `a_pc_restored_from_a_backup_does_not_fork_its_own_history`,
  `f10_the_sequencer_after_a_restart_writes_once_it_has_pulled_and_never_before`.

## Run one pass

```mermaid
sequenceDiagram
    participant tick as WindowTick
    participant app as App
    participant sync as WorkPackSync
    participant host as Work Pack
    participant ui as Interface

    loop when the window opens, then 60 seconds after each pass
        tick->>app: App::pass
        app->>sync: push the outbox
        sync->>host: put grants, section files and events
        loop each Work Pack this PC remembers or newly finds
            app->>sync: pull
            sync->>host: list, fetch, set aside, put back
        end
        app->>app: measure the clock, confirm each retention shred that is due
        app->>app: deliver the due reminders
        app->>app: keep the PassView
    end
    loop every 30 seconds
        ui->>app: sync_status
        app-->>ui: the last pass with N-17, N-19, what was left unchecked and any failure
    end
```

The headless run, `--deliver-due`, makes the same pass once and exits.

- **Code:** `WindowTick` and `App::pass` in `apps/desktop/src-tauri/src/reminders.rs`,
  `App::sync` in `apps/desktop/src-tauri/src/app.rs`.
- **Decisions:** [ADR-0028](../adr/ADR-0028-one-reminder-tick-and-a-mode-b-send-bound-to-its-provider.md),
  [ADR-0042](../adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md),
  [ADR-0047](../adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md),
  [ADR-0049](../adr/ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md).
- **Held by:** `adr_0049_what_the_windows_pass_found_is_readable_from_the_sync_status_afterwards`,
  `adr_0049_a_pass_that_failed_says_why_in_the_sync_status`,
  `e_10_every_owed_reminder_is_sent_once_and_recorded_from_confirmation_to_the_deadline`,
  `adr_0045_a_headless_deliver_due_run_exits_75_when_the_data_folder_is_in_use`,
  `adr_0047_a_pass_whose_sync_cannot_reach_the_share_still_sends_the_due_reminder`,
  `adr_0047_a_pass_whose_sync_fails_still_sends_the_due_reminder`,
  `adr_0029_a_failed_push_escalation_emails_the_authority`,
  `adr_0029_a_failed_email_escalation_does_not_email_the_authority_again`,
  `adr_0029_a_push_reminder_with_no_route_emails_the_authority`,
  `adr_0029_an_email_reminder_with_no_route_does_not_email_the_authority`,
  `n_03_a_due_in_app_milestone_reminder_raises_an_alert`,
  `n_03_a_due_os_milestone_reminder_is_claimed_and_shown_in_the_app`,
  `standby_a_bid_manager_pc_does_not_send_a_due_email_at_its_scheduled_time`,
  `standby_the_authority_names_a_second_pc`,
  `standby_the_named_pc_sends_a_due_email_after_15_minutes_with_no_authority_attempt`,
  `standby_the_named_pc_does_not_send_after_15_minutes_when_the_authority_already_tried`,
  `standby_a_failed_authority_attempt_stops_the_named_pc`,
  `standby_the_named_pc_sends_a_due_push_on_the_production_pass_after_15_minutes`.
- **Runbooks:** [how to respond to a sync alert or a clock alert](../runbooks/respond-to-a-sync-or-clock-alert.md),
  [how to respond to an escalated reminder](../runbooks/respond-to-an-escalated-reminder.md).

## Enrol a PC

```mermaid
sequenceDiagram
    actor holder as Key holder
    participant newpc as New PC
    actor authority as Authority
    participant apc as Authority's PC

    holder->>newpc: open KotevIQ
    newpc-->>holder: this PC's public keys and this PC's code
    holder->>authority: the keys, in a message
    holder->>authority: this PC's code, read aloud
    authority->>apc: add the PC to the device list, check its code, sign the next serial
    apc-->>authority: the signed directory file
    authority->>holder: the file, by any channel
    authority->>holder: the code of the Authority's key, read aloud
    holder->>newpc: the file and the code as heard
    newpc->>newpc: does the directory verify, list this PC, and carry a key with that code?
    alt yes
        newpc->>newpc: pin the Authority's key
    else no
        newpc-->>holder: the reason, and nothing is pinned
    end
```

The call is part of the control. A code that arrives in the same message as the file proves
nothing, because whoever sent the file could send the code.

- **Code:** `App::this_pc` and `App::pin_authority` in
  `apps/desktop/src-tauri/src/enrolment.rs`, `OrgDirectory::enrol` in
  `crates/kotev-sync/src/directory.rs`.
- **Decisions:** [ADR-0015](../adr/ADR-0015-enrol-a-pc-by-fingerprint.md),
  [ADR-0016](../adr/ADR-0016-distribute-the-device-directory-through-the-work-pack.md),
  [ADR-0039](../adr/ADR-0039-enrol-a-new-pc-from-the-app.md).
- **Held by:** `uc_16_this_pc_shows_the_public_keys_the_authority_lists_and_the_code_that_checks_them`,
  `adr_0015_a_pc_the_authority_listed_pins_its_key_with_the_code_read_aloud`,
  `adr_0015_each_refusal_crosses_as_its_own_code_and_pins_nothing`,
  `adr_0015_a_pc_that_trusts_one_authority_refuses_another_authoritys_key`.
- **Runbook:** [how to enrol a PC](../runbooks/enrol-a-pc.md).

## Open a tender and deliver its first key

```mermaid
sequenceDiagram
    participant creator as Creating PC
    participant host as Work Pack
    participant team as Team PC

    creator->>creator: open_work_pack makes the first key
    creator->>creator: write the creation, which commits to that key and names the sequencer
    Note over creator: The Work Pack ID is a hash of the creation and of this PC
    creator->>host: put one grant for each active device and one for the recovery key
    creator->>host: put the creation event
    team->>host: list
    team->>host: get the newest directory
    team->>host: get the grant in this PC's own slot
    team->>team: may its signer grant epoch 1?
    team->>team: take the creation's name from a first-key grant
    team->>host: get the creation, and no other event
    alt the creation opens with the key and commits to it
        team->>team: keep the key
        team->>host: get the other events
        team->>team: open, store and fold them
    else it commits to another key
        team->>host: set the grant aside
        Note over team,host: The Authority's PC grants the slot again on its next sync
    end
```

- **Code:** `WorkPackSync::open_work_pack`, `deliver_keys`, `take_key_grants` and
  `creation_commits_to` in `crates/kotev-sync/src/round.rs`, `creation_workpack` in
  `crates/kotev-crypto/src/names.rs`.
- **Decisions:** [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md),
  [ADR-0030](../adr/ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md),
  [ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md),
  [ADR-0051](../adr/ADR-0051-a-pc-finds-the-creation-by-the-name-a-first-key-grant-gives-and-a-file-it-cannot-read-does-not-hold-a-first-key-back.md).
- **Held by:**
  `uc_06_a_pc_with_only_its_identity_and_a_directory_takes_the_first_key_by_grant_and_reaches_the_creators_state`,
  `a_first_key_the_creation_does_not_commit_to_is_set_aside_and_granted_again`,
  `a_copy_of_the_creation_sealed_under_another_key_still_commits_to_the_real_first_key`,
  `the_pull_that_takes_a_first_key_from_the_authority_reads_the_creation_and_no_other_event_twice`,
  `an_unreadable_or_junk_event_file_beside_the_creation_does_not_delay_a_first_key`,
  `f7_a_second_creation_event_opens_another_work_pack_and_cannot_take_over_the_tender`.

## Remove a PC

```mermaid
sequenceDiagram
    actor authority as Authority
    participant apc as Authority's PC
    participant host as Work Pack
    participant team as Team PC
    participant gone as Removed PC

    authority->>apc: sign a directory that lists the PC as inactive
    authority->>apc: App::rotate_key naming the PC
    apc->>host: pull, so the rotation has seen the PC's last events
    apc->>apc: make a fresh key for the first epoch above the tender's that nothing this PC sees uses
    apc->>apc: write the rotation, which commits to the new key, under the old key
    apc->>host: put the directory, the grants for the PCs that stay, then the rotation
    team->>host: pull
    team->>team: adopt the directory, open the rotation with the old key
    team->>team: keep the new key, because the rotation commits to it
    gone->>host: pull
    Note over gone,host: No grant of the new key is sealed to this PC
    Note over team,gone: Its events outside the rotation's causal past count for nothing on every PC
```

Pull before you rotate. A removed PC keeps exactly the events the Authority's PC held when it
rotated, and `App::rotate_key` refuses to rotate while the Work Pack is out of reach.

- **Code:** `App::rotate_key` in `apps/desktop/src-tauri/src/app.rs`,
  `WorkPackSync::rotate_key` in `crates/kotev-sync/src/round.rs`, the removal rule in
  `crates/kotev-domain/src/fold.rs`.
- **Decisions:** [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md),
  [ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md),
  [ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md),
  [ADR-0047](../adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md).
- **Held by:** `uc_16_a_rotation_through_the_app_pulls_first_so_the_removed_pc_keeps_what_it_wrote_before`,
  `uc_16_a_successor_pc_reads_the_whole_history_and_the_replaced_pc_is_cut_off_from_the_new_epoch`,
  `e_07_a_rotation_is_refused_while_the_directory_still_lists_the_removed_pc_as_active`,
  `c_10_a_rotation_event_from_anyone_but_the_authority_is_stored_refused_and_moves_no_epoch`,
  `i5_removal_keeps_the_past_holds`.
- **Runbook:** [how to respond when a laptop is lost or a key holder leaves](../runbooks/lost-or-departed-laptop.md).

## Replace a lost Authority PC

The Authority's PC orders every tender's events and removes the other PCs, so it cannot be removed
like any other PC. The organisation takes its keys back with the recovery kit, every team PC pins
the new Authority key, and the new PC takes over each tender.

```mermaid
sequenceDiagram
    actor shares as Two share holders
    participant newpc as New Authority PC
    participant host as Work Pack
    participant team as Team PC
    actor holder as Team PC's key holder

    holder->>newpc: the code of the old Authority key, read aloud
    newpc->>newpc: sign a directory with the old PC inactive and this PC active
    shares->>newpc: two shares, typed
    newpc->>host: recover_keys reads the recovery grants and the events
    newpc->>newpc: keep each key that its epoch's first event commits to, then wipe the recovery key
    Note over newpc: No key of an epoch that two rotations of the sequencer name (EPOCH_CONTESTED)
    newpc->>holder: the code of the new Authority key, read aloud
    holder->>team: the new directory and the code, confirming the replacement
    team->>team: pin the new Authority key, and write AuthorityKeyRePinned to the audit log
    holder->>team: take_over_proposal with the lost PC, the time of the loss and the new PC
    team->>host: pull, and put a grant of each later key in the new PC's slot
    team->>team: propose from the times this PC first held each event and first saw each PC listed
    team-->>holder: the event to keep as a code of 58 symbols, the PC to remove, the PCs to review
    holder->>newpc: the code, read aloud and typed
    newpc->>newpc: keep_from_code checks the checksum
    newpc->>host: App::sync, so this PC holds the event to keep
    shares->>newpc: two shares, typed
    newpc->>host: App::take_over reads the grant in this PC's slot and the recovery grants
    newpc->>newpc: fold with the take-over. Which rotation starts the key epoch that it leaves?
    alt the vault or a grant holds the key that this rotation commits to
        newpc->>newpc: keep that key, and write the take-over that the recovery key attests
        newpc->>host: put the take-over at once
        newpc->>host: set aside each recovery grant of a key that its epoch's rotation does not commit to
    else no such key
        Note over newpc: TAKE_OVER_UNSEALABLE. Nothing is written
    end
    team->>host: pull
    Note over team,host: Every event the lost PC wrote after the kept event counts for nothing on every PC
    newpc->>host: sign a directory with the removed PCs inactive, then rotate each tender's key
```

The proposal starts on a team PC because the new PC first held everything after the loss, the
thief's back-dated events included. A team PC that synced before the loss can tell them apart from
its own clock, which a thief cannot set. The new PC is refused the proposal with
`NotSyncedBeforeTheLoss`.

A thief that holds the lost PC can write a second rotation for a key epoch, on a fork of the
spine. Which of the two rotations a fold counts then depends on which events a PC holds. So a PC
that holds no key of that epoch keeps none, and reports each grant of it as `EPOCH_CONTESTED`. The
take-over cuts the fork. The new PC takes the key on the fold that includes the take-over, and
each other PC takes it once it holds the take-over. A PC never gives up a key that it holds for a
fork. The fold still refuses one take-over: after the thief handed the role to a PC that it
listed, a take-over that keeps an event of the other branch. Keep the event before the fork then.
That take-over cuts the contested epoch, so the new PC never opens an event that a team PC seals
under it before that team PC pulls the take-over, and its fold leaves the team's later events
waiting.

- **Code:** `App::recover_keys`, `App::take_over_proposal`, `keep_code`, `keep_from_code`,
  `App::take_over` and `App::reanchor` in `apps/desktop/src-tauri/src/app.rs`,
  `WorkPackSync::take_over_proposal`, `take_over_removing`, `candidate_keys`, `read_ahead`,
  `settled` and `contested_epochs` in `crates/kotev-sync/src/round.rs`,
  `WorkPackService::take_over` in `crates/kotev-app/src/service.rs`, the take-over rules in
  `crates/kotev-domain/src/fold.rs`.
- **Decisions:** [ADR-0031](../adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md),
  [ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md),
  [ADR-0041](../adr/ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md),
  [ADR-0043](../adr/ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md),
  [ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md),
  [ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md),
  [ADR-0049](../adr/ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md),
  [ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md).
- **Held by:** `uc_13_two_shares_of_the_recovery_kit_reopen_every_epoch_of_a_tender_on_a_new_authority_pc`,
  `r53_f1_a_forked_rotation_of_the_thief_is_settled_by_the_take_over_which_takes_the_honest_key`,
  `r53_f1_the_new_pc_never_keeps_the_key_of_the_thiefs_forked_rotation`,
  `r53_f1_with_no_key_the_surviving_rotation_commits_to_the_take_over_is_refused_and_nothing_is_written`,
  `r53_f1_a_pc_listed_after_the_ceremony_takes_every_key_and_reads_the_tender`,
  `r53_f2_a_recovery_grant_deleted_after_the_loss_is_made_up_by_a_team_pcs_grant_to_the_new_pc`,
  `r53_probe_after_a_hand_over_to_the_thiefs_second_pc_the_new_pc_keeps_no_key_of_the_thiefs`,
  `b1_a_withdrawal_the_thief_back_dated_to_before_the_loss_is_not_kept_and_stands_on_no_pc`,
  `b3_a_retention_request_the_thief_back_dated_is_not_kept_and_91_days_later_no_sync_purges_the_tender`,
  `p2_an_honest_pc_that_first_wrote_after_the_loss_is_never_proposed_for_removal_at_most_listed_for_review`,
  `p1_one_take_over_through_the_app_naming_a_puppet_member_and_a_puppet_authority_cuts_all_three_on_every_pc`,
  `uc_13_a_take_over_from_the_sequencer_this_pc_sees_cuts_a_thiefs_hand_over_to_a_puppet_on_every_pc`,
  `k1_after_a_take_over_cut_the_thiefs_rotation_a_rotation_through_the_app_gives_a_key_the_stolen_pc_cannot_open`,
  `adr_0049_a_keep_read_aloud_names_the_same_event_and_a_typing_error_is_refused`,
  `f9_a_restored_sequencer_whose_last_event_is_lost_everywhere_re_anchors_with_two_shares_and_writes_on`.
- **Runbooks:** [how to replace the Authority's PC](../runbooks/replace-the-authority-pc.md),
  [how to recover with the recovery kit](../runbooks/recover-with-the-recovery-kit.md).

## Delete a tender after retention

Nobody starts this. The Authority's PC warns for a week (N-18) and then asks, on a pass of the open window
or of the scheduled run.

```mermaid
sequenceDiagram
    participant apc as Authority's PC
    participant host as Work Pack
    participant creator as PC that created the tender
    participant other as Every PC

    apc->>apc: raise N-18, a week before the retention date
    apc->>apc: request_retention_shred, once the date has passed and N-18 has stood for a week
    apc->>host: put the request
    creator->>host: pull
    creator->>creator: did this PC create the tender, and has retention passed on its clock, counted from when it first held the close?
    opt yes
        creator->>creator: write the confirmation
        creator->>host: put the confirmation
    end
    other->>host: pull
    other->>other: the fold proves the shred
    other->>other: one transaction deletes the events, read models, keys and section files, and leaves a tombstone
    Note over other,host: A tombstoned Work Pack takes no event, key or file again
```

Only the PC that created the tender confirms, because the creation names that device before any
loss, and a thief cannot add one. The fold counts the confirmation only when that PC never held
the sequencer role in the tender. So a tender that the Authority's own PC created, and a tender
whose creating PC is gone, is deleted only by the early deletion with two shares. The app sends no
request for such a tender, and says so in the alert and in the outcomes panel.

- **Code:** `App::request_due_shreds` in `apps/desktop/src-tauri/src/retention.rs`,
  `App::request_retention_shred` and `confirm_due_shreds` in
  `apps/desktop/src-tauri/src/app.rs`, `confirm_retention_shred` in
  `crates/kotev-app/src/service.rs`, the shred rule in `crates/kotev-domain/src/fold.rs`.
- **Decisions:** [ADR-0066](../adr/ADR-0066-the-authoritys-pc-asks-for-a-due-deletion-by-itself-after-a-week-of-warning.md),
  [ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md),
  [ADR-0035](../adr/ADR-0035-a-confirming-pc-counts-retention-from-its-own-policy.md),
  [ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md).
- **Held by:** `fr_23_the_window_warns_for_a_week_and_then_deletes_a_closed_tender_on_every_pc`,
  `fr_23_a_pc_that_was_off_when_the_period_ended_warns_for_a_week_first`,
  `a_retried_retention_request_is_written_once`,
  `s1_a_pc_that_did_not_create_the_tender_is_told_only_its_creator_confirms_the_deletion`,
  `a_back_dated_close_by_the_sequencer_does_not_get_this_pcs_confirmation`,
  `fr_23_fr_88_after_a_shred_a_pull_cannot_decrypt_the_work_pack_and_the_pc_holds_no_key_event_or_draft_of_it`,
  `fr_88_a_stolen_authority_pc_alone_cannot_destroy_an_open_tender_with_a_zero_day_close`.
- **Runbook:** [how to delete a tender early](../runbooks/delete-a-tender-early.md), for the
  deletion that two share holders attest.

## Repair the Work Pack folder

Whoever can write to the shared folder can delete a file or overwrite one. They can only delay the
team.

```mermaid
sequenceDiagram
    participant someone as Someone with folder access
    participant host as Work Pack folder
    participant fetcher as PC that fetches
    participant holder as PC that holds the right bytes

    someone->>host: overwrite an event file
    fetcher->>host: pull, get the file
    fetcher->>fetcher: no listed device signed these bytes for this name
    fetcher->>host: set the file aside, under a name that never parses
    Note over fetcher: The report lists it, and N-17 rises
    holder->>host: pull, list
    holder->>holder: the listing lacks an event this PC holds
    holder->>host: put the very bytes back
    fetcher->>host: pull, get the file, open it
```

A deleted key grant comes back on a pull of a PC that may grant it. The Authority's PC grants
each slot that the listing lacks, for every key epoch that it holds. The PC that created the
tender does so for the first key. Any other PC grants a later key to one slot, the Authority's
PC's. So a new Authority PC gets a later key even when its
recovery grant is deleted.

The creation can be swapped for a copy sealed under another key, by the PC that wrote it. Every
PC that holds the creation and the first key puts its own copy back when the listed copy does not
open with that key.

- **Code:** `Transport::set_aside` in `crates/kotev-app/src/ports.rs`,
  `crates/kotev-sync/src/folder.rs`, `put_back`, `grant_again`, `grant_held` and
  `keep_creation` in `crates/kotev-sync/src/round.rs`.
- **Decisions:** [ADR-0042](../adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md),
  [ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md),
  [ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md).
- **Held by:** `f8_one_overwritten_event_file_is_set_aside_and_put_back_whole`,
  `f8_an_overwritten_event_file_is_set_aside_by_the_pc_that_fetches_it_and_put_back_by_its_holder`,
  `f7_one_deleted_key_grant_is_reported_and_granted_again`,
  `r53_f5_a_deleted_grant_is_granted_again_when_the_rotation_skipped_an_epoch`,
  `r53_f2_a_pc_that_is_not_the_authoritys_grants_a_later_key_to_the_authoritys_pc_alone`,
  `r53_f3_a_team_pc_puts_back_the_creation_the_stolen_creating_pc_resealed`,
  `r53_f3_two_copies_of_the_creation_that_both_open_are_left_as_they_are`,
  `a_deleted_or_overwritten_directory_is_put_back_by_a_pc_that_holds_it`,
  `ransomware_a_section_file_overwritten_in_the_folder_is_caught_before_decrypting_and_put_back`.
- **Runbook:** [how to respond to a sync alert or a clock alert](../runbooks/respond-to-a-sync-or-clock-alert.md).

## Store and set aside a key grant on the hosted Work Pack

```mermaid
sequenceDiagram
    participant granter as Granting PC
    participant server as Hosted Work Pack API
    participant recipient as PC the grant is sealed to
    participant apc as Authority's PC

    granter->>server: PUT the grant, in a request this device signed
    server->>server: is the device registered and a member, and is the request fresh?
    server->>server: does the grant verify for exactly this slot? If not, 400
    server->>server: may its signer grant this epoch, by the registry? If not, 403
    alt the slot is empty
        server-->>granter: 201
    else the slot holds the same bytes
        server-->>granter: 200
    else the slot holds other bytes
        server-->>granter: 409, and the stored grant stays
    end
    recipient->>server: GET the grant in its own slot
    recipient->>recipient: does the epoch's first event commit to this key?
    opt it does not
        recipient->>server: DELETE the slot with the hash of the bytes it saw
        server->>server: does the slot still hold exactly those bytes?
        server-->>recipient: the grant is set aside
        apc->>server: on its next sync, PUT a grant for the empty slot
    end
```

The server never opens a grant and holds no content key. It reads the clear fields it already
checked and compares a hash.

When the recovery kit changes, the Authority's PC takes each recovery grant out in the same way, with the hash of the
bytes it saw, and stores one for the new kit. The server lets no other PC do this
([ADR-0085](../adr/ADR-0085-a-new-recovery-kit-counts-only-once-it-is-on-paper-and-an-interrupted-key-change-ends-itself.md)).

The server's rule is narrower than a PC's in one case. A PC keeps a later key that any active
device granted to the Authority device's own slot. The server answers 403 to that grant, and the
PC that sent it lists it as refused and goes on. So on the hosted Work Pack a new Authority PC
gets a later key from the recovery slot alone.

- **Code:** `services/workpack-api/src/api.rs`, `services/workpack-api/src/auth.rs`,
  `services/workpack-api/src/registry.rs`, the client in `crates/kotev-sync/src/hosted.rs`.
- **Decisions:** [ADR-0014](../adr/ADR-0014-hosted-work-pack-api.md),
  [ADR-0046](../adr/ADR-0046-the-hosted-work-pack-takes-a-key-grant-only-from-a-device-that-may-grant-it-and-a-directory-from-any-member.md),
  [ADR-0050](../adr/ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md),
  [ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md).
- **Held by:** `adr_0046_a_key_grant_is_stored_only_from_a_device_that_may_grant_its_epoch`,
  `adr_0046_the_server_stores_a_grant_exactly_when_a_pc_would_keep_its_key`,
  `adr_0053_the_server_still_refuses_a_team_pcs_grant_of_a_later_key_to_the_authoritys_slot`,
  `r53_f2_a_grant_the_work_pack_refuses_to_store_is_reported_and_does_not_stop_the_round`,
  `adr_0050_a_device_sets_aside_only_a_grant_in_its_own_slot_and_only_the_bytes_it_saw`,
  `adr_0050_a_first_key_the_creating_pc_sealed_wrong_is_set_aside_by_its_recipient_and_granted_again`,
  `a_replayed_request_with_an_altered_body_is_refused`,
  `nothing_the_server_writes_or_logs_holds_a_byte_of_plaintext`.
