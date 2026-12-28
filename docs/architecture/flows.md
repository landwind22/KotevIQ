# Flows

This page follows the things that move through KotevIQ: data across the trust boundaries, an
event, a content key, a tender, and one round of sync. Each flow names the code that runs it, the
decision records behind it and the tests that hold it. It describes the tree on 2026-12-24.

[Sequences](sequences.md) shows the same operations as calls between parties, in order.
[System context](context.md) names the parties.

## Data across the boundaries

A PC sends four kinds of object to the Work Pack, each sealed or signed on the PC first. A shared
folder also holds the passages that a Bid Manager offers, and the file names and notes of a Proven Set
that somebody hands over. No tender content leaves in the clear, and the PC's own files stay on it.

```mermaid
flowchart LR
    subgraph pc ["On the PC only"]
        files["The key holder's own files"]
        index["Search index"]
        drafts["Section drafts"]
        store[("kotev.db<br/>events, keys, section files,<br/>audit log")]
        secrets[("OS secret store<br/>store key, device identity")]
    end
    subgraph wp ["In the Work Pack"]
        events["events/<br/>sealed and signed"]
        objects["objects/<br/>sealed"]
        keys["keys/<br/>sealed to one device, signed"]
        directory["directory/<br/>signed, not encrypted"]
        offers["offers-*.json<br/>sealed to the Authority's PC, signed"]
    end
    others["The other PCs"]

    files -->|"read-only"| index
    drafts -->|"the owner publishes a version"| store
    secrets -->|"opens"| store
    store -->|"each event, sealed under the epoch's key"| events
    store -->|"each published version, sealed"| objects
    store -->|"each content key, sealed to one device"| keys
    store -->|"the directory the Authority signed"| directory
    index -->|"a passage that the Bid Manager offers by hand"| offers
    events --> others
    objects --> others
    keys --> others
    directory --> others
    offers -->|"only the Authority's PC"| others
```

An event is sealed under its epoch's key and signed by its device. A section file is sealed and
named by the hash of its sealed bytes. A key grant is sealed to one device and signed. A directory
is signed and not encrypted, so the host can read each device's ID, public keys, licence key ID,
role and status. It holds no name of a person or a tender.

The key holder's own files and unpublished drafts have no arrow out of the PC, and no code path
gives them one. The search index has one: a Bid Manager can offer a single passage to the Authority,
and only the PC of the Authority can open it
([ADR-0078](../adr/ADR-0078-the-bid-manager-can-offer-a-passage-from-the-own-files-and-a-draft-rests-on-it-first.md)).
A section is private until its owner marks it publishable
(FR-86).

- **Code:** `WorkPackSync::push` and `WorkPackSync::pull` in `crates/kotev-sync/src/round.rs`.
- **Decisions:** [ADR-0003](../adr/ADR-0003-enforce-layers-with-a-tested-script.md), which lets
  only five crates link a network client, and
  [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md).
- **Held by:** `one_tender_runs_end_to_end_across_four_pcs_with_no_network`,
  `nothing_the_server_writes_or_logs_holds_a_byte_of_plaintext`,
  `fr_86_nothing_is_published_from_a_section_marked_private`.

## The life of an event

```mermaid
flowchart TD
    cmd["A command on this PC"] --> draft["Drafted against the fold<br/>of the events this PC holds"]
    draft -->|"the domain refuses it"| nothing["Nothing is written"]
    draft -->|"allowed"| named["Named by the hash of its content"]
    named --> commit["One store transaction:<br/>the event, an outbox row,<br/>the read models, an audit entry"]
    commit -->|"push"| sealed["Sealed under the epoch's key,<br/>signed by the device"]
    sealed --> host[("events/ in the Work Pack")]
    host -->|"another PC's pull"| opens{"Does it open?<br/>name, signature,<br/>directory, key"}
    opens -->|"this PC lacks the key"| later["Not taken.<br/>Read again on the next pull"]
    opens -->|"no listed device signed these bytes"| aside["Set aside and reported"]
    opens -->|"yes"| stored["Stored with its envelope"]
    stored --> fold{"The fold"}
    fold -->|"an event in its past is missing"| waiting["Waiting"]
    fold -->|"its device was removed before it"| removed["Removed. It counts for nothing"]
    fold -->|"a tender rule refuses it"| refused["Stored and refused"]
    fold -->|"applied in the tail"| provisional["Applied, Provisional"]
    provisional -->|"a spine event closes its batch"| final["Applied, Final"]
```

A local command and a synced event meet the same function, `TenderState::apply`. So a PC cannot
accept locally what its peers would refuse. The fold gives the same state for the same set of
events, whatever order they arrived in.

- **Code:** `WorkPackService::execute` and `WorkPackService::receive` in
  `crates/kotev-app/src/service.rs`, `Fold::of` in `crates/kotev-domain/src/fold.rs`,
  `envelope::open` in `crates/kotev-crypto/src/envelope.rs`.
- **Decisions:** [ADR-0004](../adr/ADR-0004-tender-state-is-a-fold-of-its-events.md),
  [ADR-0030](../adr/ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md),
  [ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md),
  [ADR-0033](../adr/ADR-0033-rules-decided-while-fixing-the-review-of-the-new-fold.md).
- **Held by:** `a_command_commits_its_event_outbox_row_read_model_and_audit_entry_together`,
  `a_refused_command_writes_nothing`, `events_arriving_in_any_order_give_the_same_read_model`,
  `a_synced_event_that_breaks_a_rule_is_stored_reported_and_not_applied`,
  `a_synced_event_whose_parents_have_not_arrived_waits_as_pending`,
  `an_event_waits_for_its_epoch_key_and_opens_once_the_grant_arrives`,
  `n_17_a_tampered_envelope_is_refused_and_reported_while_the_others_still_apply`.

## The life of a content key

One content key serves one tender for one epoch. The event that starts an epoch commits to the
epoch's key: the creation for epoch 1, a rotation for each later epoch.

```mermaid
flowchart TD
    make["open_work_pack or rotate_key<br/>makes a fresh key"] --> commits["The creation or the rotation<br/>carries the key's commitment"]
    make --> grants["Sealed once to each active device<br/>and once to the recovery key"]
    grants -->|"put before the event<br/>that brings the key into use"| host[("keys/ in the Work Pack")]
    host -->|"a PC's pull"| may{"Signed by a device<br/>that may grant this slot<br/>of this epoch?"}
    may -->|"no"| refused["Refused and set aside.<br/>A PC that may grant the slot<br/>grants it again"]
    may -->|"yes"| contest{"Do two rotations of the sequencer<br/>name this epoch, on a fork<br/>that no take-over cut?"}
    contest -->|"yes, and this PC<br/>holds no key of the epoch"| ahead["EPOCH_CONTESTED.<br/>The grant stays. The PC reads the listed events<br/>with the key in memory and keeps no key"]
    contest -->|"no"| reads{"Can the PC read the event<br/>that starts the epoch?"}
    reads -->|"not yet"| waits["The grant stays in the folder<br/>and is checked again"]
    reads -->|"yes"| matches{"Does that event<br/>commit to this key?"}
    matches -->|"no"| aside["KEY_NOT_COMMITTED.<br/>Set aside, and a PC that may grant<br/>the slot grants it again"]
    matches -->|"yes"| kept["Kept in the store"]
    kept --> opens["Opens and seals<br/>the epoch's events"]
    kept -->|"the tender is shredded"| destroyed["Destroyed with the tender"]
```

For epoch 1, the PC that created the tender or the Authority's PC may grant. For a later epoch,
the Authority's PC may grant every slot, and any other active PC may grant one slot, the
Authority's PC's own. A new Authority PC gets a later key that way when its recovery grant is
gone. A rotation takes the first epoch above the tender's that no event this PC holds, no grant
in the Work Pack and no key in this PC's store uses, so no epoch is used twice.

A PC keeps the key that it holds. A pull replaces a stored key in one case: a take-over cut the
rotation that the key came from, and the counted rotation of that epoch commits to another key.
While an epoch is contested, a PC with no key of it keeps none. The take-over that cuts the fork
settles which rotation starts the epoch. The new Authority PC takes the key when it writes that
take-over, and every other PC takes it once it holds the take-over.

- **Code:** `open_work_pack`, `rotate_key`, `deliver_keys`, `take_key_grants`, `settled`,
  `contested_epochs`, `take_over_removing` and `recover_keys` in
  `crates/kotev-sync/src/round.rs`, `grant::may_grant` in `crates/kotev-crypto/src/grant.rs`.
- **Decisions:** [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md),
  [ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md),
  [ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md),
  [ADR-0051](../adr/ADR-0051-a-pc-finds-the-creation-by-the-name-a-first-key-grant-gives-and-a-file-it-cannot-read-does-not-hold-a-first-key-back.md),
  [ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md).
- **Held by:**
  `adr_0053_a_later_key_goes_from_any_active_pc_to_the_authoritys_own_slot_and_to_no_other`,
  `r53_f1_the_new_pc_never_keeps_the_key_of_the_thiefs_forked_rotation`,
  `r53_f1_a_pc_listed_after_the_ceremony_takes_every_key_and_reads_the_tender`,
  `r53_f1_a_rotation_from_a_pc_that_never_held_the_sequencer_role_contests_no_epoch`,
  `r53_probe_a_removal_the_thief_writes_makes_no_pc_give_up_its_key`,
  `a_held_key_the_counted_rotation_does_not_commit_to_is_replaced_by_the_one_it_does`,
  `uc_06_a_pc_with_only_its_identity_and_a_directory_takes_the_first_key_by_grant_and_reaches_the_creators_state`,
  `a_first_key_the_creation_does_not_commit_to_is_set_aside_and_granted_again`,
  `a_grant_of_a_key_the_counted_rotation_does_not_commit_to_is_refused_and_granted_again`,
  `r44_k3_no_member_keeps_a_key_the_thief_granted_for_a_future_epoch_with_no_rotation`,
  `e_07_a_revoked_pc_gets_no_key_of_the_new_epoch_and_a_later_key_from_anyone_but_the_authority_is_refused`,
  `f7_one_deleted_key_grant_is_reported_and_granted_again`.

## The life of a tender

```mermaid
stateDiagram-v2
    [*] --> Draft: TenderCreated
    Draft --> Open: DeadlineConfirmed
    Open --> WithAuthority: ImportedForPolish
    WithAuthority --> Approved: ApprovalReleased
    Approved --> Open: ReviewDecided, sent back
    Approved --> Open: DoubtSettled, corrected or struck
    WithAuthority --> Open: DoubtSettled, corrected or struck
    Approved --> Submitted: TenderSubmitted
    Submitted --> Closed: OutcomeRecorded
    Draft --> Closed: OutcomeRecorded, withdrawn
    Open --> Closed: OutcomeRecorded, withdrawn
    WithAuthority --> Closed: OutcomeRecorded, withdrawn
    Approved --> Closed: OutcomeRecorded, withdrawn
    Closed --> Shredded: a shred the fold proves final
    Shredded --> [*]
```

The status is a result of the fold, not a stored field. A take-over that cuts events back moves
the tender to the status it had at the kept event. So a withdrawal that a thief wrote after that
event stands on no PC, and the tender has the status it had before.

After a release, each section owner accepts it or sends it back for their own section. One section sent
back moves the tender to `Open`. Every owner can then publish a draft again, and the next release is the
next round. Missing answers do not stop the Authority from saving the bid pack.

The Bid Manager or the Authority can flag a requirement that the AI read wrong, or a text of the last release that is
wrong. An open flag holds the next release. When the Authority corrects or strikes what was flagged, the tender goes back
to `Open` ([ADR-0076](../adr/ADR-0076-only-the-two-who-run-the-bid-call-the-ais-work-wrong-and-an-open-flag-holds-the-release.md)).

A closed tender is shredded in one of two ways.

| Way | Who asks | What makes it final |
|---|---|---|
| After retention | The Authority, as the tender's sequencer, once the retention date has passed | A confirmation from the PC that created the tender, written once retention has passed on that PC's own clock, counted from when it first held the close. It counts only when that PC never held the sequencer role in the tender. When it did, or when it is gone, only the early way works |
| Early, at the client's request | The Authority, with two share holders typing their shares | The recovery key's attestation on the request |

When the fold proves the shred, the store deletes the tender's events, outbox rows, read models,
content keys and section files in one transaction and leaves a tombstone. A tombstoned Work Pack
takes no event, key or file again.

- **Code:** `TenderState::apply` in `crates/kotev-domain/src/state.rs`, `Fold::of`,
  `App::review_release` in `apps/desktop/src-tauri/src/release_review.rs`,
  `confirm_retention_shred` in `crates/kotev-app/src/service.rs`, `WorkPackSync::shred`.
- **Decisions:** [ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md),
  [ADR-0035](../adr/ADR-0035-a-confirming-pc-counts-retention-from-its-own-policy.md),
  [ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md),
  [ADR-0068](../adr/ADR-0068-each-owner-answers-a-release-and-one-section-sent-back-opens-the-bid-again.md).
- **Held by:** `uc_10_a_rejected_review_reopens_the_tender_for_a_new_round`,
  `uc_10_a_mistake_found_after_the_release_goes_back_and_the_next_round_carries_the_correction`,
  `fr_88_an_early_shred_with_two_shares_purges_on_every_pc_and_one_without_them_purges_nowhere`,
  `s1_a_pc_that_did_not_create_the_tender_is_told_only_its_creator_confirms_the_deletion`,
  `a_retention_confirmation_counts_retention_from_when_this_pc_first_held_the_close`,
  `every_split_of_a_shredding_set_into_pulls_ends_in_the_same_tombstone`.
- **Runbook:** [how to delete a tender early](../runbooks/delete-a-tender-early.md).

## One round of sync

`App::sync` runs one round. The window runs it every minute, and the headless run runs it once.

```mermaid
flowchart TD
    start["App::sync"] --> push["Push the outbox, oldest first"]
    push --> discover["List the Work Pack folder.<br/>Find folders this PC does not remember"]
    discover --> each{"For each remembered<br/>and each new Work Pack"}
    each -->|"a new folder that held no tender<br/>and has not changed"| skip["Skip it"]
    each -->|"otherwise"| pull["Pull it"]
    pull -->|"new, and it folds to a tender"| remember["Remember it in local.json"]
    pull -->|"the pull fails"| failed["Name it in SyncReport::failed.<br/>Go on with the next"]
    pull --> clock["Measure this PC's clock against<br/>the PCs that wrote in the last day"]
    remember --> clock
    skip --> clock
    failed --> clock
    clock --> due["Write each retention confirmation<br/>that has come due, and push again"]
    due --> report["SyncReport:<br/>N-17, N-19, offline, what was put back"]
```

A pull of one Work Pack runs its phases in a fixed order, because each phase needs what the phase
before it took.

```mermaid
flowchart TD
    tomb{"Tombstoned on this PC?"} -->|"yes"| stop["Take nothing"]
    tomb -->|"no"| list["List the Work Pack"]
    list --> dirs["Directories:<br/>adopt each newer one the pinned key signed,<br/>put back the one this PC holds"]
    dirs --> grants["Key grants:<br/>keep each key its epoch's first event commits to"]
    grants --> again["Grant again each key slot the listing lacks.<br/>Only the PCs that may grant it"]
    again --> events["Events, in passes:<br/>open, store and fold what this PC lacks,<br/>then take the grants a new rotation unlocked"]
    events --> shred{"Did the batch<br/>carry a final shred?"}
    shred -->|"yes"| purge["The tender is purged.<br/>Destroy its keys"]
    shred -->|"no"| files["Fetch the section files<br/>of the published versions"]
    files --> back["Put back each event and section file<br/>this PC holds that the listing lacks"]
    back --> creation["On each PC that holds the creation and the first key:<br/>put the creation back when the listed copy<br/>does not open with that key"]
```

A bad or missing object never blocks the others. An object that cannot be taken yet is listed as
waiting and read again on the next pull: its key or its device's directory entry has not arrived,
it is missing, or the folder failed. Waiting raises no alert. An object refused for good is listed
as refused, and `SyncReport::raises_n_17` is then true. It is also true when a stored event breaks
a tender rule, a removed PC is still writing, the fold reports something new, a Work Pack's pull
failed, or the Work Pack has been out of reach for more than an hour. A grant of a contested key
epoch is listed as refused too, on each pull until a take-over settles the epoch.

An entry of the wrong kind never blocks a push or a pull. Where a folder belongs, a file or a link
counts as missing. Where an object's file belongs, the listing passes over a folder or a link. The
next put at that name renames the entry to a `.set-aside.` name and writes the object. When the
operating system refuses the rename, the put fails with `NOT_PLAIN`. A key grant or a directory
that cannot be written then does not hold back the event that needs it, and the PCs that may write
it report it on every pull. One Work Pack whose pull fails does not stop the round:
`SyncReport::failed` names it, and the window's pass shows its failure in `sync_status`. A folder
inside a Work Pack that refuses this PC fails that pull with `NO_ACCESS`. Only the shared folder
itself out of reach counts as offline.

- **Code:** `App::sync` and `App::pass` in `apps/desktop/src-tauri/src/app.rs` and
  `apps/desktop/src-tauri/src/reminders.rs`, `WorkPackSync::pull` in
  `crates/kotev-sync/src/round.rs`, `FolderTransport` in `crates/kotev-sync/src/folder.rs`.
- **Decisions:** [ADR-0016](../adr/ADR-0016-distribute-the-device-directory-through-the-work-pack.md),
  [ADR-0042](../adr/ADR-0042-a-sync-reads-what-it-needs-repairs-the-folder-and-judges-clocks-by-what-absence-cannot-explain.md),
  [ADR-0045](../adr/ADR-0045-one-process-per-data-folder-and-a-sync-folds-only-work-packs-it-does-not-remember.md),
  [ADR-0047](../adr/ADR-0047-the-app-names-what-a-take-over-removes-the-window-sends-due-reminders-and-a-failed-start-says-why.md),
  [ADR-0049](../adr/ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md),
  [ADR-0054](../adr/ADR-0054-an-entry-of-the-wrong-kind-in-the-work-pack-folder-is-set-aside-and-one-work-pack-that-fails-stops-no-other.md).
- **Held by:** `pushing_twice_and_pulling_twice_change_nothing`,
  `f11_a_sync_that_brings_nothing_new_reads_no_work_pack_in_full`,
  `a_sync_pulls_a_folder_without_a_tender_again_only_once_its_listing_changes`,
  `an_object_deleted_from_the_folder_comes_back_at_the_next_sync_of_any_pc_that_holds_it`,
  `f8_an_overwritten_event_file_is_set_aside_by_the_pc_that_fetches_it_and_put_back_by_its_holder`,
  `n_19_a_sequencer_clock_a_month_behind_raises_the_clock_alert_on_the_other_pcs`,
  `adr_0049_what_the_windows_pass_found_is_readable_from_the_sync_status_afterwards`,
  `r54_a_folder_planted_at_the_next_key_slot_is_set_aside_and_the_pc_it_is_for_takes_its_key`,
  `r54_a_folder_planted_at_the_next_directory_serial_is_set_aside_and_every_pc_takes_that_directory`,
  `r54_a_file_where_the_keys_folder_belongs_stops_no_pull_and_the_keys_are_granted_again`,
  `r54_a_name_the_folder_cannot_clear_holds_the_rotation_back_from_no_pc_and_is_reported_on_every_pull`,
  `r54_a_file_named_like_a_work_pack_is_not_one_and_stops_no_pc_whether_it_sorts_before_or_after_the_tender`,
  `r54_a_folder_whose_keys_entry_is_a_file_stops_no_pc_whether_it_sorts_before_or_after_the_tender`,
  `r54_one_work_pack_whose_pull_fails_stops_no_other_and_is_reported_on_every_pass`,
  `r54_a_folder_named_like_a_work_pack_that_refuses_every_pc_is_a_failed_pull_and_not_an_outage`,
  `r54_a_folder_of_the_work_pack_that_refuses_this_pc_is_a_refusal_and_not_an_outage`,
  `r54_entries_planted_at_the_temporary_names_that_would_follow_one_seen_stop_no_push`,
  `r54_two_pcs_that_set_one_entry_aside_at_once_both_find_the_name_clear`,
  `r54_a_kind_folder_that_is_moved_away_while_it_is_listed_is_no_outage`,
  `r54_an_outage_at_a_key_slot_still_holds_the_rotation_back`,
  `c_19_a_hostile_listed_name_or_link_cannot_reach_outside_the_folder`.
- **Runbook:** [how to respond to a sync alert or a clock alert](../runbooks/respond-to-a-sync-or-clock-alert.md).
