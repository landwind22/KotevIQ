# How to respond when a laptop is lost or a key holder leaves

Use this guide when a key holder's PC is lost or stolen, or when a key holder leaves the
organisation. The goal is that the old PC can read nothing published after the next sync, that
nothing it writes afterwards counts, and that the work stays with the organisation.

The Authority performs every step. Only the Authority key can revoke or reassign a key (C-10).
If the lost PC is the Authority's own, follow
[how to replace the Authority's PC](replace-the-authority-pc.md) instead.

**Status.** The operations are built and tested end to end. On the Organisation screen, each
person under **People and their PCs** has **Change this person**, which holds **Revoke the key**,
**Hand over the key** and **Stop using this PC**. The same panel has **Sign and download the
directory**. The Operations screen of each tender has **Shut a PC out of this tender**. Each PC has
**Wipe this PC's index of past bids**, which asks you to type WIPE, and **Destroy local data on this PC**. Each step below names the screen control that
does the work.

## What removal does and does not do

- The Authority marks the PC inactive in the signed device directory and rotates every open
  tender. The new key is granted only to the active PCs, so the old PC cannot open anything
  published after the rotation.
- The removal takes effect through the rotation, tender by tender. Until you rotate a tender,
  the old PC can still write to it, even though the directory lists it as inactive.
- The rotation keeps exactly the old PC's events that the Authority's PC holds when it rotates,
  refused or applied. Every later event of the old PC counts for nothing, whatever date it
  carries. So pull before you rotate. An event of the old PC that has not reached your PC when
  you rotate counts for nothing everywhere.
- What the old PC wrote before your rotation, and your PC had pulled, stays in the tender. That
  includes anything written after the laptop was lost, so rotate as soon as the directory is
  signed ([ADR-0024](../adr/ADR-0024-harden-the-event-fold-against-a-modified-client.md)).
- The other PCs take the new directory from the Work Pack on their next sync. Nobody imports
  anything by hand.
- Each remaining PC takes the new key only from a grant whose key the rotation commits to. A key
  anyone else hands out for that epoch is refused and set aside, and the Authority's PC grants the
  slot again on its next sync ([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)).
- Removal cannot reach into the lost PC. Whatever that PC synced before stays on its disk, with
  the keys it was granted. OS disk encryption (FR-101), the encrypted local store and the app
  lock protect it.
- What a removed Bid Manager's PC offered to the Authority stops counting, and a draft that rests on
  it can no longer be accepted. The Bid Manager offers those passages again from the new PC
  ([ADR-0078](../adr/ADR-0078-the-bid-manager-can-offer-a-passage-from-the-own-files-and-a-draft-rests-on-it-first.md)).
- A removed PC does not come back. If the laptop is found, enrol it again as a new PC.
- A tender is deleted after its retention period only when the PC that created it confirms the
  deletion. If the lost or departing PC created a tender, no other PC can take that place, and
  that tender is deleted only by [how to delete a tender early](delete-a-tender-early.md), with
  two shares ([ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).

## If the laptop is lost or stolen

1. Tell your IT team. If the PC is enrolled in device management, ask them to lock or wipe it.
   Ask them to confirm that disk encryption was on.
2. On the Organisation screen, find the person under **People and their PCs**. Select **Change
   this person**, then **Revoke the key**. Check the name in the question and select **Revoke the
   key** again. The key's slot in your package becomes free (C-01). The
   revoke also marks that PC inactive. A PC added after the key ring was first opened is on
   the ring, so the same revoke still finds it
   (`uc_16_a_pc_added_after_the_key_ring_is_first_read_can_still_be_revoked`).
   The app refuses to add a PC under a revoked key
   (`uc_13_a_revoked_key_cannot_be_added_back_as_an_active_pc`).
   Marking a PC inactive does not free its key slot. Revoke the key before you add a
   different key. Marking a PC inactive leaves that key issued and unbound
   (`uc_13_marking_a_pc_inactive_releases_that_device_on_the_key_ring`).
3. On your PC, select **Sync Work Pack**, so your PC holds the last events the lost PC wrote.
   The rotation keeps exactly the lost PC's events your PC holds.
4. If the PC is still listed as active, select **Stop using this PC** for that person, check the device
   ID in the question, and select **Stop using this PC** again. Then select **Sign and download the directory**.
   The signing refuses a list with more active devices than your package has keys (C-01).
5. Rotate every open tender at once and name the PC as removed. On the Operations screen, open
   **Shut a PC out of this tender**, choose the PC by the name of its person, and select **Change the
   key of this tender**. Check the names in the question and select **Change the key of this tender**
   again. The list holds only PCs that you stopped using in step 4. The app pulls
   each tender before it rotates and uploads the rotation at once. The app refuses the rotation while
   the directory still lists the PC as active.
6. If someone else must go on with the person's sections meanwhile, open the Operations screen of each
   tender. Under **Who owns each section**, choose that colleague and select **Save the owners**. The
   answers and evidence move with the section
   ([ADR-0062](../adr/ADR-0062-a-person-chooses-who-owns-each-section-and-a-section-moves-with-its-work.md)).
7. Select **Sync Work Pack**.
8. To give the person a replacement PC, follow [how to enrol a PC](enrol-a-pc.md).
9. If the lost PC held personal data, ask your data protection officer whether the loss must be
   reported under your country's law.

## If a key holder leaves

1. On their own screen, the outgoing holder lists the files that matter under **Files for your
   successor** and selects **Hand the list over** (UC-16). Each PC of the team gets a sealed copy with
   its next sync. Then they select **Sync Work Pack**, until the top of the screen no longer shows
   **Changes that wait on this PC**. What has not arrived before step 4 counts for nothing afterwards.
2. On the Organisation screen, find the outgoing holder under **People and their PCs** and select
   **Change this person**. Type the successor's name and select **Hand over the key**. Check both
   names in the question and select **Hand over the key** again. The hand-over marks the old PC inactive.
3. On your PC, select **Sync Work Pack**, so your PC holds the last events the old PC wrote.
   The rotation keeps exactly the events your PC holds when you write it. Anything the old PC
   writes that the rotation has not seen counts for nothing on every PC.
4. Enrol the successor's PC. Follow [how to enrol a PC](enrol-a-pc.md). The add binds that PC
   to the reassigned key
   (`uc_16_a_successor_enrolled_after_reassign_is_bound_and_can_be_revoked`). Rotate every
   open tender at once.
5. On the successor's PC, select **Sync Work Pack**. The list is under **Lists handed over in the
   team** (`fr_96_a_successor_who_joins_later_reads_what_the_holder_before_them_handed_over`).
6. On the old PC, go to **This PC** at the foot of any screen. Open **Wipe this PC's index
   of past bids**, type `WIPE`, and select **Wipe this PC's index of past bids**. Then open
   **Destroy local data on this PC**. If it names changes that only this PC has, stop. They came
   after the rotation, so a sync does not save them, also when the number goes away. Write them again
   on the successor's PC first. Then type `DESTROY`, and select **Destroy local data**.
   Then uninstall KotevIQ. If the old PC is not available, the organisation's offboarding
   policy must wipe it.

## Check that it worked

- On a remaining PC, the tender's key epoch went up after the sync. It can skip a number: a
  rotation never uses an epoch that an earlier, cut rotation or a stray key grant already used.
- The successor's PC opens the tender with what the old PC wrote.
- If the old PC syncs again, its new events change nothing on the remaining PCs.
- Only the tender's sequencer, normally the Authority's PC, can rotate. A rotation written on
  any other PC is refused.
