# How to respond when a laptop is lost or a key holder leaves

Use this guide when a key holder's PC is lost or stolen, or when a key holder leaves the
organisation. The goal is that the old PC can read nothing published after the next sync, that
nothing it writes afterwards counts, and that the work stays with the organisation.

The Authority performs every step. Only the Authority key can revoke or reassign a key (C-10).
If the lost PC is the Authority's own, follow
[how to replace the Authority's PC](replace-the-authority-pc.md) instead.

**Status.** The operations are built and tested end to end. The screens are not. A step that
needs a screen says **not available in the app yet** and names the function that does the work.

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
- A removed PC does not come back. If the laptop is found, enrol it again as a new PC.
- A tender is deleted after its retention period only when the PC that created it confirms the
  deletion. If the lost or departing PC created a tender, no other PC can take that place, and
  that tender is deleted only by [how to delete a tender early](delete-a-tender-early.md), with
  two shares ([ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).

## If the laptop is lost or stolen

1. Tell your IT team. If the PC is enrolled in device management, ask them to lock or wipe it.
   Ask them to confirm that disk encryption was on.
2. Revoke the key that was bound to that PC. The key's slot in your package becomes free
   (C-01). **Not available in the app yet:** the operation exists as `KeyRing::revoke`, which
   returns the PC to remove.
3. On your PC, pull each open tender, so your PC holds the last events the lost PC wrote. The
   rotation keeps exactly the lost PC's events your PC holds. **Not available in the app yet:**
   the operation exists as `WorkPackSync::pull`.
4. Mark that PC inactive in the device list, sign the list with the next serial and take it up.
   The signing refuses a list with more active devices than your package has keys (C-01).
   **Not available in the app yet:** the operations exist as `kotev_crypto::directory::sign`
   and `OrgDirectory::adopt`.
5. Rotate every open tender at once and name the PC as removed. The app pulls each tender
   before it rotates and uploads the rotation at once. **Not available in the app yet:** the
   operation exists as `App::rotate_key(workpack_id, removed)`. The app refuses the rotation
   while the directory still lists the PC as active.
6. Sync. **Not available in the app yet:** the operation exists as `WorkPackSync::push`.
7. To give the person a replacement PC, follow [how to enrol a PC](enrol-a-pc.md).
8. If the lost PC held personal data, ask your data protection officer whether the loss must be
   reported under your country's law.

## If a key holder leaves

1. Ask the outgoing holder to hand over their Proven Set list and notes to the organisation's
   archive (UC-16).
2. Reassign the key to the successor. **Not available in the app yet:** the operation exists
   as `KeyRing::reassign`, which returns the PC to remove.
3. On your PC, pull each open tender, so your PC holds the last events the old PC wrote. The
   rotation keeps exactly the events your PC holds when you write it. Anything the old PC writes
   that the rotation has not seen counts for nothing on every PC.
4. Enrol the successor's PC. Follow [how to enrol a PC](enrol-a-pc.md). Its steps mark the old
   PC inactive and rotate each tender. Rotate every open tender at once.
5. On the successor's PC, import the Proven Set list.
6. On the old PC, uninstall KotevIQ and choose to destroy local data (**not available in the
   app yet**). If the old PC is not available, the organisation's offboarding policy must wipe
   it.

## Check that it worked

- On a remaining PC, the tender's key epoch went up after the sync. It can skip a number: a
  rotation never uses an epoch that an earlier, cut rotation or a stray key grant already used.
- The successor's PC opens the tender with what the old PC wrote.
- If the old PC syncs again, its new events change nothing on the remaining PCs.
- Only the tender's sequencer, normally the Authority's PC, can rotate. A rotation written on
  any other PC is refused.
