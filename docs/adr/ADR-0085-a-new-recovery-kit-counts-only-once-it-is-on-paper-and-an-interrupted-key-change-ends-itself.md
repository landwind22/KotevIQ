---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A new recovery kit counts only once it is on paper, and an interrupted key change ends itself

## Context and Problem Statement

A review of the key ceremonies on 29 December 2026 looked at what a crash, a missing folder or a lost licence leaves
behind:

- **A change of the recovery kit could lose the kit.** The app put the new kit in force first and showed its shares
  afterwards. When the PC stopped in between, the old sheets were worthless and nobody had seen the new ones. The first
  kit does not have this fault: two of its sheets are typed back before anything depends on them
  ([ADR-0060](ADR-0060-the-first-authority-starts-the-organisation-in-the-app-and-the-work-pack-folder-is-chosen-in-the-window.md)).
- **Some tenders could stay with the old kit, and nothing said which.** A tender that could not be reached at the moment
  of the change kept a grant for the old kit until a person selected "Finish the change of kit". The screen then reported
  success whatever the app had answered.
- **The old grants stayed in the shared folder**, renamed beside the new ones, so the old kit still opened them there.
- **On the hosted service, a change of kit could not finish.** Only the PC that a grant is sealed to could take it out
  ([ADR-0050](ADR-0050-the-hosted-work-pack-lets-the-pc-a-key-grant-is-sealed-to-set-it-aside.md)). No PC holds the
  recovery key, so nobody could replace a recovery grant.
- **An organisation with more than five keys could not replace its lost Authority PC** without a new licence for the new
  PC. The licence had gone with the old one.
- **A revoke or a hand-over that was cut short left the removed PC active** in the signed directory.

## Considered Options

For the kit:

- Show the shares first, put the kit in force once two of them are typed back.
- Keep the shares on the disk until a person says that they are printed.
- Keep both kits in force for some time.

For the licence limit during a replacement:

- Ask for a licence only when a directory lists more active PCs than the one before.
- Give each organisation a second licence for a spare PC.

## Decision Outcome

1. **Two steps.** `next_recovery_kit` takes two shares of the kit in force, makes the next kit, and shows its three
   sheets. Nothing is signed, and the app remembers only the public half and the attestation of the old kit, in memory.
   `change_recovery_kit` takes two shares of the *new* kit, typed from the paper, and only then signs the directory. A PC
   that stops before that leaves the old kit in force. HashiCorp Vault has the same step for the shares of its own key
   ([rekey with verification](https://developer.hashicorp.com/vault/docs/commands/operator/rekey)).
   Each kit has a code of five characters, made from its public key. It stands on each sheet, and every message about
   the kit names it, so nobody has to guess which sheets a message means. The check of the kit in use tells nobody to
   destroy a sheet: a person can run it when the new kit is printed and not yet in force.
2. **The app remembers which tenders wait.** Before the directory is signed, `local.json` lists every tender of this PC.
   Each sync moves the tenders it could read, and takes them off the list. A tender that this PC hears of only after a
   change joins the list, because the PC that opened it may not have known the new kit. The screen says to keep the old
   sheets for as long as the list is not empty. The list covers the tenders on this PC, and a team PC that has not
   synced can still create one that needs the old kit. So the screen asks for a sync of every PC and a second check
   before anybody destroys the old sheets. Two sheets of the kit in force can be typed back again, and the answer is the
   same, because the first answer can be lost. A new Authority PC gets keys back with sheets of the kit in force or of
   any earlier one that the directory names, because a tender that still waits opens only with those.
3. **The Authority's PC makes each recovery grant itself.** The PC that opens a tender makes the first one, and it may not
   have heard of the kit in force. The Authority's PC replaces it at its next pull, and again if a sync tool brings it
   back. It first reads every event that the Work Pack lists. While one that can be a rotation cannot be read, or a
   rotation waits for an event before it, it leaves the grant of another PC where it is and moves the tender to no new
   kit: a second rotation can say that the other grant holds the only right key. Only a PC of the Authority writes
   rotations, and only while it has charge of the tender. So an unreadable event holds nothing up when the kit or this PC
   shut its writer out, or when every PC that had charge is this one or shut out in that way: then no other PC can have
   been given charge, unless a hand-over of this PC still waits. A removal that any other PC wrote is no proof, because a
   thief can have written it on a branch that this PC does not see as one yet. An event of a PC that the directory does
   not list counts only while a newer directory is there that this PC could not read: anybody can write one under a made-up
   name. A file that is too large for an event holds nothing up either, and a damaged one is set aside. Every other file
   that cannot be read, opened or kept counts as a possible rotation.
4. **A replaced recovery grant is destroyed.** `Transport::destroy` takes out exactly the bytes that were seen, and leaves
   no copy in the Work Pack: not what was set aside from the same slot either, because an old kit can still open a grant
   that was refused for a changed byte. A damaged grant is destroyed too when the Authority's PC holds the key, and set
   aside when it does not, because it may be the only copy of that key. The folder deletes the file under its own name,
   since a crash would leave a renamed one. Every transport has to say how it does this, so none keeps a copy by default.
   The new grant is made before the old one goes, so only the upload can fail in between. The next pull fills an empty
   slot. A pull does not fill the slot of an epoch that no event on this PC names, which a restore can leave.
   `local.json` notes that epoch before its grant goes, and the next sync writes the new one. The folder cannot compare
   and delete in one step. Only the Authority's PC destroys objects, and there a lock keeps two overlapping syncs from
   doing it at once. Other objects are still set aside, because their bytes are evidence.
5. **The hosted service lets the Authority's PC of a tender take out its recovery grants**, and nobody else.
6. **A directory needs a licence only when it lists more active PCs than the one before.** The limit is for keys that an
   organisation adds. Replacing a PC, revoking a key and changing the kit add none.
7. **Each sync of the Authority's PC ends a removal that was cut short**: a PC whose key was revoked or handed over, and
   that the directory still lists as active, becomes inactive. It goes by a note that this PC makes before it changes
   anything else, and by its own key ring, which has to say that the key has left that PC. If the key ring could not be
   saved, the removal failed as a whole and the person sees that. A key ring that a lost Authority PC left in the shared folder removes nobody by itself, because
   whoever has that PC can write one.
8. **The directory changes one step at a time.** Two changes at once would start from the same directory, and one of them
   would be lost. Neither the kit nor another sync can change anything while a tender moves, so it counts as moved only
   when its grants are sealed to the kit that is in force at that moment, and when the Work Pack holds no recovery grant of this PC that it could not move. A grant of another PC for a key
   that no counted rotation names does not hold a tender back, or a removed PC could do that for ever.
9. **The directory carries every change of the kit**, each attested by the kit before it. Only the newest directory
   reaches a PC. When it named only the last change, a PC that had missed two refused that directory and every later
   one, also after a person confirmed the code, and nothing could bring it back.

Shares on the disk were rejected, because the kit is there for the day that the disk is lost or stolen. Two kits in force
were rejected, because people change a kit when a sheet was seen, and the seen sheet would keep working.

## Consequences

- Good, because no crash, at any point, leaves an organisation without a kit that works.
- Good, because an organisation keeps its keys when it loses the PC with the licence.
- Bad, because the holders of the new sheets have to be there, or two of the sheets do, for the second step.
- Bad, because the app forgets a kit that waits when it closes. The new sheets are then worthless, and the screen says so.
- Bad, because a change of the kit does not change the key of a tender. Whoever holds the old kit *and* a copy of the
  Work Pack from before the change can still open what that copy holds. Backups and the version history of a shared folder
  are such copies. The
  [runbook](../runbooks/replace-the-authority-pc.md) says to change the key of each open tender as well.
- Bad, because whoever holds the Authority's PC can take the recovery grants out of the hosted Work Pack, and a new
  Authority PC gets later keys there only from those grants. That PC could already delete the whole Work Pack
  ([ADR-0014](ADR-0014-hosted-work-pack-api.md)), so no more can be lost, but this is less visible. The server logs each
  one with its device and slot. The operator ends it by taking the lost PC out of the registry, and a backup of the
  server's store holds what was taken out.
- Bad, because an organisation without a licence can go on with more than five keys after a replacement. It can add none.

## Confirmation

- `uc_13_a_new_kit_counts_only_once_two_of_its_shares_are_typed_back` restarts the PC between the two steps.
- `uc_13_the_next_sync_moves_the_tenders_that_a_change_of_kit_could_not_reach` takes the folder away during the change,
  and reads every file in it afterwards with both kits.
- `uc_13_a_tender_that_a_pc_opened_before_it_heard_of_the_new_kit_moves_to_it_too`.
- `uc_13_a_pc_that_heard_of_neither_of_two_changes_of_the_kit_follows_both` and
  `uc_13_a_pc_that_missed_two_changes_of_the_recovery_key_follows_both`.
- `uc_13_the_old_sheets_get_back_the_keys_of_a_tender_that_a_change_of_kit_did_not_reach`,
  `uc_13_a_grant_for_the_old_kit_that_another_pc_brings_back_does_not_stay` and
  `uc_13_a_grant_for_a_key_that_no_rotation_names_does_not_hold_a_tender_back`.
- `uc_13_changes_of_the_directory_at_the_same_time_each_count`.
- `uc_13_a_change_of_kit_whose_answer_was_lost_can_be_confirmed_again` and
  `uc_13_a_grant_that_no_event_names_reaches_the_new_kit_also_when_the_pc_stops_after_deleting_the_old_one`.
- `uc_13_a_failed_revoke_does_not_leave_the_key_issued`, also after a sync.
- `uc_13_the_next_sync_ends_a_revoke_or_a_hand_over_that_was_cut_short` and
  `uc_13_a_key_ring_that_the_lost_pc_left_in_the_folder_removes_nobody_by_itself`.
- `adr_0085_a_rotation_that_arrives_with_a_pull_saves_the_recovery_grant_of_its_key`,
  `adr_0085_an_event_that_cannot_be_read_yet_saves_the_recovery_grant`,
  `adr_0085_a_rotation_that_waits_for_another_event_may_name_the_right_key`,
  `adr_0085_a_rotation_that_this_pc_may_not_read_saves_the_recovery_grant`,
  `adr_0085_a_rotation_that_this_pc_cannot_keep_saves_the_recovery_grant`,
  `adr_0085_a_removal_on_a_forked_chain_hides_no_unread_rotation`,
  `adr_0085_a_removal_that_neither_the_kit_nor_this_pc_wrote_hides_no_unread_rotation`,
  `adr_0085_a_pc_that_never_had_charge_of_a_tender_holds_up_nothing_in_it`,
  `adr_0085_an_unread_event_of_a_pc_that_can_have_been_given_charge_saves_the_recovery_grant`,
  `adr_0085_an_event_of_a_pc_that_an_unread_directory_can_list_saves_the_recovery_grant`,
  `adr_0085_only_an_unread_event_that_can_count_as_a_rotation_holds_up_the_recovery_grants` and
  `uc_13_a_key_that_the_last_pull_contests_is_not_reported_as_back`.
- `uc_13_a_replacement_authority_pc_lists_six_keys_without_a_licence_and_needs_one_for_a_seventh`.
- `a_deleted_or_overwritten_recovery_grant_is_granted_again_before_the_kit_is_needed`, which leaves no copy of the
  damaged one.
- `adr_0085_a_destroyed_object_leaves_no_copy_and_other_bytes_stay` (folder) and
  `adr_0085_the_authoritys_pc_replaces_a_recovery_grant_and_nobody_else_does` (hosted service).
