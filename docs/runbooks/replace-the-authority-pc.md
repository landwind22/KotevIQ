# How to replace the Authority's PC

Use this guide when the Authority's PC is lost, stolen or broken, or the Authority moves to a
new PC. At the end the new PC holds every tender key, each team PC trusts the new PC's key, the
old PC can read nothing published afterwards, and nothing it writes afterwards counts.

The Authority's PC cannot be removed like any other PC, because it orders every tender's events
(it is each tender's sequencer) and it is the PC that removes the others. If the old PC is still
trusted, it hands the role over. If it is lost or stolen, the organisation gets its keys back
with the recovery kit, every key holder confirms the new Authority key, and the new PC takes over
each tender with a take-over that two share holders attest
([ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md),
[ADR-0015](../adr/ADR-0015-enrol-a-pc-by-fingerprint.md),
[ADR-0031](../adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md),
[ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md)).

Until the new PC has taken over a tender, the old PC is still that tender's sequencer, and every
PC accepts what it writes there. The take-over names the last event of the old PC to keep. Every
event the old PC wrote after it counts for nothing on every PC.

**Status.** Every step is built and tested end to end across four PCs, through the app's own
functions ([ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md),
[ADR-0043](../adr/ADR-0043-the-app-takes-over-from-the-sequencer-it-sees-and-pulls-before-its-first-write.md)).
The Operations screen has each of them as a task under **Keys and recovery**. Each task stays
closed until you select it, and says when to use it. The Organisation screen has the people,
their PCs and the signed directory. The new Authority PC reads the signed key ring from
the shared Work Pack folder, so a revoked key stays revoked
(`uc_13_a_replacement_authority_pc_reads_the_revoked_key_from_the_shared_ring`).
The first read accepts a ring signed by the old Authority PC, then the new PC signs the ring
again. Until that first read, a stolen old PC can still write the shared folder. After that
read, a ring signed by the inactive old PC is ignored
(`uc_13_an_inactive_authority_cannot_replace_the_shared_ring_after_the_new_pc_has_read_it`).
If both ring files are gone, the signed revoked-keys file still keeps a revoked key revoked
(`uc_13_the_key_ring_still_opens_after_a_revoked_key_is_replaced_and_both_ring_files_are_gone`).
An older shared ring cannot undo that revocation while the revoked-keys file remains
(`uc_13_an_older_shared_ring_cannot_undo_a_revocation`).
If the ring files and the revoked-keys file are all gone, a key whose PCs are inactive can be
listed again. The old PC itself stays inactive in the signed directory.
If both shared ring files and both revoked-keys files are rolled back, and the local copies
are gone, a revocation is lost. The directory cannot tell a revoked key from a reassigned key
that is waiting for a successor.
A damaged local `key-ring.json` falls back to the shared ring
(`uc_13_a_damaged_local_ring_still_opens_from_the_shared_ring`).
The Authority PC can still open the key ring while the shared folder is missing
(`uc_13_the_key_ring_opens_when_the_shared_folder_is_missing`).
Revoke and reassign refuse while the shared folder is missing, so the shared ring and the
revoked-keys file are not left behind
(`uc_13_revoke_refuses_when_the_shared_folder_is_missing`).
Each enrolled PC has **Replace the Authority key**. Each step below names the screen control
that does the work.

## If the old PC is still trusted

Use this when the Authority moves to a new PC and the old one still works and is under your
control.

You need two of the three people who hold a share of the recovery kit. A signed directory lists
one active Authority PC, the PC that signs it, so the new PC first lists itself with two shares.
Do all the steps in one sitting.

1. On the old PC, select **Sync Work Pack**. Then select **Sign and download the directory** on the
   Organisation screen, and copy that file to the new PC.
2. On the new PC, open KotevIQ. On **Set up this PC**, select **Replace a lost Authority PC**. Choose
   the directory of the old PC, type the code that the old PC shows, type two recovery shares, and
   select **List this PC as the Authority**.
3. On the new PC, take back the keys of each tender, as
   [Take the tender keys back](#take-the-tender-keys-back) describes from step 2 on.
4. On the new PC, select **Sign and download the directory** on the Organisation screen. Copy that
   file to the old PC.
5. On the old PC, open the Operations screen of each open tender. Under **Keys and recovery**, open
   **Hand over to a new Authority PC**. Choose the file from the new PC, read the code from the screen
   of the new PC and type it, select **Hand over**, and select **Hand over** again in the question. The
   app takes the new PC from the signed file, so nobody types a device ID. It refuses a file that
   another PC signed, and a code that does not belong to the file
   (`uc_13_an_authority_pc_that_still_works_hands_over_to_the_pc_that_signed_the_new_directory`).
6. Sync the old PC, then the new PC. The new PC is now the sequencer of each tender you handed over.
   For a hosted Work Pack, keep the old PC listed in `authority_device_id` or `team_device_ids` in the
   server registry until this step finishes uploading both the `HandOver` event and the sealed
   decision trail; move it to `former_device_ids` only after step 6 succeeds (otherwise the upload
   returns `403`).
7. Confirm the new Authority key on each team PC, as
   [Re-pin the new key on each team PC](#re-pin-the-new-key-on-each-team-pc) describes.
8. On the new PC, open **Shut a PC out of this tender** in each tender, choose the old PC, and select
   **Change the key of this tender**.
9. Retire the old PC. It keeps its own directory, so it does not follow the new Authority. It can join
   the team again only as a new PC, after a wipe. When the old PC ran **Hand over** in step 5 and synced
   in step 6, rejected, taken-back, and unreleased accepted decisions moved to the new PC sealed for it
   alone (without source file names or passages, [ADR-0108](../adr/ADR-0108-portable-authority-decision-trail-across-handover.md)).
   Check **Trace of changes** on the new PC before wiping the old one if source files or passages must be
   checked too. Wipe it as
   [how to respond when a laptop is lost or a key holder leaves](lost-or-departed-laptop.md)
   describes for a departing key holder.
10. On the new PC, enter the names of the organisation on the Organisation screen again. Do this after
    step 9: while the old PC runs, it writes its own names back to the shared folder, and the team PCs
    refuse those.

If the old PC stops working before step 5, continue with the next section.

## If the old PC is lost or stolen

### Before you start

Un-released decisions made on a lost or stolen Authority PC never leave that PC before a trusted
handover (to avoid leaking pre-release activity or timing), so only released insertions and their
reasons can be recovered after a loss ([ADR-0108](../adr/ADR-0108-portable-authority-decision-trail-across-handover.md)).

You need:

- two of the three people who hold a share of the recovery kit, each with their share;
- the new PC, with OS disk encryption on, KotevIQ installed, and its clock set right;
- one team PC that is still enrolled and synced each open tender before the loss, with its key
  holder on the call: the take-over starts there;
- a phone call or a meeting with each key holder.

Set the new PC's clock right. A wrong clock does not hold any event back, but the take-over's
time bounds the events it closes. The clock alert (N-19) warns about it on this PC, and on
every team PC once this PC, as the Authority, writes more than ten minutes ahead or more than a
day behind. After a restart, the new PC pulls each tender by itself before its first write
there. While the Work Pack folder is out of reach it cannot write, because it is now the
sequencer.

Agree with the other people who could take over that only this PC does. Two take-overs at once
are both reported, and the one with the smaller name wins.

If the old PC is lost or stolen, tell your IT team first and ask them to lock or wipe it.

### Get the last directory the old PC signed

1. On the team PC, read aloud the **Pinned Authority code** shown at the top of the window.
2. On the new PC, load the newest directory from the Work Pack, or from the team PC. The app
   checks it against that code when it takes the tender keys back, below.

### Take the tender keys back

1. On the new PC, open KotevIQ. On **Set up this PC**, select **Replace a lost Authority PC**. The new PC
   needs no licence for the keys the organisation has. It needs its own before it adds another
   beyond five. Then choose the last signed directory, type the old Authority code a team PC reads aloud, type two recovery
   shares, and select **List this PC as the Authority**
   (`uc_13_a_replacement_authority_pc_lists_itself_with_the_recovery_kit`,
   `uc_13_a_replacement_authority_pc_lists_six_keys_without_a_licence_and_needs_one_for_a_seventh`).
2. For each Work Pack, take back the keys with the old directory, the code read on the team PC,
   and two share holders typing their shares as
   [how to recover with the recovery kit](recover-with-the-recovery-kit.md) describes. The
   rebuilt recovery key exists only for that call. The new PC keeps only each key epoch's own key:
   the key the tender's creation commits to, and the key each rotation it holds commits to. It
   pulls as it goes, so one call takes back a tender several key epochs in. A recovery grant of a
   key no event commits to is listed as refused and its key is not kept ([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)).
   If the thief wrote a second rotation for a key epoch, the new PC keeps no key of that epoch
   at this step. It lists that epoch's recovery grant as refused, with "two rotations of the
   sequencer name this key epoch and no take-over chose". That is expected. The take-over takes
   the key ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).
   If the first key is refused because the stored creation does not open with it, sync a team
   PC and take the keys back again. Each team PC that holds the creation puts it back.
   If the app says that the recovery could not read the tender, the keys it took back are kept:
   run it again. Then select **Sync Work Pack**. On the Operations screen this step is
   **Get back the keys of this tender**.
3. Check that each tender opens on the new PC with its whole history.

### Re-pin the new key on each team PC

Until a team PC is re-pinned, it reports the new directory as refused on every sync. That is
expected. It keeps working with the old directory, in which the old PC is still the Authority.
A re-pinned PC and one not yet re-pinned put their own directory back in the Work Pack on each
sync, because neither can tell the other's key from a stranger's. This stops once every team PC
is re-pinned, so re-pin them all in one sitting.

In this window the old PC can still grant keys to the team PCs. A team PC keeps a key only when
the rotation it counts for that key's epoch commits to it, so a key the thief grants without a
rotation, or for an epoch the new PC names later, is never kept ([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)).
A team PC also never gives up a key that it holds because of an event the thief writes.

On its first sync after the re-pin, a team PC grants each later tender key that it holds to the
new PC. So the new PC gets a later key even when someone deleted that key's recovery grant from
the shared folder. The new PC keeps such a key only when the rotation that it counts commits to
it ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).
On the hosted Work Pack the server refuses that grant, and the team PC's sync report lists it as
refused. There the new PC gets a later key from the recovery grant alone.

1. On the new PC, read the code of the new Authority key aloud to the key holder.
2. On the team PC, go to **This PC** at the foot of any screen and open **Replace the Authority
   key**. Choose the new signed directory, type the code, and select **Confirm the new Authority
   key**.
3. Repeat for each active key holder. The team PC writes the replacement to its audit log as
   `AuthorityKeyRePinned`.

### Take over each tender

Do these steps as soon as the last team PC is re-pinned. The take-over starts on a team PC, not
on the new PC. The new PC first held everything after the loss, the thief's back-dated events
included, so it cannot tell them from the old PC's. A team PC that synced before the loss can,
from its own clock, which a thief cannot set
([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md),
[ADR-0049](../adr/ADR-0049-the-take-over-proposal-comes-from-a-team-pc-as-a-code-read-aloud-and-the-window-keeps-what-its-last-pass-found.md)).

1. Find out when the old PC was lost or stolen. The take-over keeps the old PC's events written
   before that time, and nothing after it.
2. On the team PC, for each open tender, ask the app for the take-over proposal, giving the old
   PC, the time of the loss and the new PC. The team PC pulls first. The proposal has three parts:
   - the event of the old PC to keep: the last one written before the time of the loss that the
     team PC held before that time, as a code of 58 letters and digits in groups of five;
   - the old PC, to remove;
   - the PCs the team PC first saw listed after the loss, to review.

   A PC that did not see the old PC listed before the loss, such as the new PC, is refused: "This
   PC did not sync the tender before the loss". A team PC that held nothing of a tender before the
   loss gives no code for it. In both cases, ask on another team PC. On the Operations screen of
   the Bid Manager's PC or an Authority PC, this step is **Report a lost or stolen Authority PC**.
   Choose the lost PC by the name of its person. The directory of the team PC does not list the new
   PC yet: choose **A PC that is not in this list** and type its device ID, which the Organisation
   screen of the new PC shows. Type the time of the loss as a date and time in the zone of the PC you
   type it on; the field names that zone. Then select **Get the code**. The list to review appears
   under the code as **PCs to check together**.
3. The team PC's key holder reads the code aloud on the call, and the person at the new PC types
   it. Never take the code from a message: a code that travels in a message proves nothing. The
   code ends in a checksum, so a typing error is refused, as with a recovery share. Check the
   event with the person who knows when the PC was lost. A typing error is refused on the
   Operations screen.
4. Go through the list to review together, by key holder and role as the newest directory names
   them. Remove with the take-over the old PC, and every PC on the list that nobody in the team
   recognises, such as a PC the thief listed. The list may also hold an honest PC listed between
   the team PC's last sync and the loss, so check it with the person who knows the team. A PC
   listed before the loss is never on it, however late it first wrote. A PC the take-over names
   counts for nothing after the event you keep
   ([ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).
5. On the new PC, pull each open tender, so the new PC holds the event to keep. Then write a
   take-over in every open tender at once, with the event typed and the PCs to remove, with two
   share holders typing their shares. The rebuilt recovery key attests each take-over and exists
   only for that call. On the Operations screen this step is **Take over from the lost PC**. If the
   directory does not list a PC to remove, type its device ID.

   The app takes over from the PC that is the sequencer now, as the new PC sees it. If the thief
   handed the role to another Authority device it listed, or rotated this PC out of the tender,
   the take-over still cuts back to the kept event: every device that held the role after it is
   removed, and everything they wrote after it counts for nothing
   ([ADR-0041](../adr/ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md)).
   Once this PC is a tender's sequencer, the app refuses a second take-over there.

   The app locks the take-over under the key of the state that the take-over leaves. It looks
   for that key in this PC's store, in the grant that a team PC put in this PC's slot, and in the
   recovery grant. It keeps a key only when the rotation that the take-over leaves in force
   commits to it. So a second rotation that the thief wrote for the same key epoch gives this PC
   no key of the thief's. When the app refuses a take-over, it writes nothing
   ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).

   If the app refuses the take-over because the kept event is not on the spine, keep the last
   spine event before the loss instead. The app refuses it that way when the thief forked the old
   PC's history before the loss. It also refuses it that way when the thief handed the role to a
   PC that it listed and the event you keep is on the other branch of the fork. Then keep the
   last event before the fork.

   If the app refuses with "This PC cannot lock the take-over under the key of the event you
   keep", this PC found no key that the rotation commits to, or the kept event leaves the tender
   in the last key epoch, after which no rotation could shut the old PC out. Sync a re-pinned
   team PC, sync this PC, and try again. If the app still refuses, keep an earlier event. When
   two rotations name one key epoch, keep the last event before both. That drops what the old PC
   wrote after it.

   Keeping the last event before a fork costs more. A team PC that writes in the tender before it
   syncs the take-over locks that event under a key this PC never gets. This PC never opens the
   event, and it does not count anything the team writes after it. So ask the team not to write
   in that tender until their PC has synced. If this PC holds the thief's key because it synced
   while the honest rotation was missing from the folder, it never opens what the team wrote
   under the honest key before the loss, and it does not count the team's later work either. The
   app cannot repair either case yet
   ([ADR-0053](../adr/ADR-0053-a-take-over-settles-a-contested-key-epoch-any-pc-grants-a-later-key-to-the-authoritys-pc-and-every-holder-puts-the-creation-back.md)).
6. Sync the new PC, then each team PC. Then sign a directory that lists every PC you removed as
   inactive, and rotate each tender's key on the new PC, naming them. The rotation stops them
   reading anything new. It skips any key epoch the thief used, so the new key is one only the
   team holds. The app pulls the tender before it rotates and uploads the rotation at once.
   On the Organisation screen, select **Sign and download the directory**. On the Operations screen
   of each tender, open **Shut a PC out of this tender**, choose each PC you removed, and select
   **Change the key of this tender**. Check the names in the question and select **Change the key of
   this tender** again.
7. If a share of the kit was exposed or a share holder has left, change the kit on the
   Authority's PC while that PC still works. Two holders of the current kit type their shares
   on the Operations screen under **Change the recovery kit** and select **Make a new kit**. Print
   the three new sheets, then select **I have the three new sheets**. Type two of the new sheets
   from the paper and select **Start using the new kit**. The old kit works until then, also when
   the PC stops in between
   (`uc_13_a_new_kit_counts_only_once_two_of_its_shares_are_typed_back`). Keep the old sheets while
   the app says that some tenders still open only with the old kit. Each sync moves the tenders that
   are left, and **Check the kit in use** says when none is. It names the kit by the code of five
   characters on its sheets. Give each new sheet to a different person. A PC that has not
   heard of the change can still create a tender that needs the old kit. So sync every team PC, sync the
   Authority's PC after them, and select **Check the kit in use** once more. On the hosted Work
   Pack, first join every tender on the Authority's PC (**Join a tender by its ID**), because the
   check covers only the tenders on this PC. Then destroy the sheets with another code.
   After the change, no grant in the Work Pack opens with the old kit
   (`uc_13_the_authority_changes_the_recovery_kit_when_two_current_shares_attest_it`). An older copy
   of the Work Pack, such as a backup, still opens with it. If somebody may have seen two old sheets,
   also change the key of each open tender as step 6 describes. A stolen
   Authority PC cannot swap the kit, because a directory changes the recovery key only when
   the current kit attests that change
   (`uc_13_a_directory_changes_the_recovery_key_only_when_the_current_kit_attests_the_change`,
   `uc_13_no_directory_after_the_pin_changes_the_recovery_key_even_under_the_pinned_key`).

## If the Authority's own PC was restored from a backup

Use this when the Authority's PC is not lost but was restored from a backup, and its last own
event was lost everywhere: no PC and no folder holds it. The PC then refuses to write, because
writing would fork its own history. It also refuses to go on without the event, as a team PC
may: it answers that the sequencer re-anchors instead (`REANCHOR_INSTEAD` from
`App::continue_without_own_event`).

On Windows the PC may not refuse, because the record that tells it about its last event is kept
in the data folder and came back with the backup. Re-anchor anyway when you know that the PC
wrote an event after the backup and that the event is lost.

1. Make sure no other copy of the PC's last event exists: sync every team PC and check the
   shared folder. If one turns up, sync this PC and stop; it can write again.
2. On the Authority's PC, open Operations. Under **Keys and recovery**, open **Continue after this PC
   was restored from a backup**, type the two printed shares, and select **Continue from the
   backup**. The PC stays the sequencer, and its lost event changes nothing if it turns up
   later. The app uploads the re-anchor at once.
3. Sync the Authority's PC, then each team PC.

## Check that it worked

- The Organisation screen of the new PC lists the names of the organisation. A new PC starts without them,
  so enter them there once the old PC is shut out.
- On a team PC, each tender shows the new PC as its sequencer.
- The sync report on each team PC lists no object as refused. If the old PC writes after the
  take-over, its events change nothing. That is the take-over working.
- Each tender reports the take-over as cutting the old PC's events after the one you kept.
- A deletion after the retention period still needs the PC that created the tender. A PC the
  thief listed cannot confirm one, so a thief cannot delete a tender without two shares.
- The audit log on each team PC has one `AuthorityKeyRePinned` entry.
