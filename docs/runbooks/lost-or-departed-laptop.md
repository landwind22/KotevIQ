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

- The Authority marks the PC inactive in the signed device directory and rotates each tender.
  The new key is granted only to the active PCs, so the old PC cannot open anything published
  after the rotation.
- The rotation event names the removed PC. Every PC refuses an event that PC writes after the
  rotation. Everything it wrote before stays in the tender.
- The other PCs take the new directory from the Work Pack on their next sync. Nobody imports
  anything by hand.
- Removal cannot reach into the lost PC. Whatever that PC synced before stays on its disk, with
  the keys it was granted. OS disk encryption (FR-101), the encrypted local store and the app
  lock protect it.
- A removed PC does not come back. If the laptop is found, enrol it again as a new PC.

## If the laptop is lost or stolen

1. Tell your IT team. If the PC is enrolled in device management, ask them to lock or wipe it.
   Ask them to confirm that disk encryption was on.
2. Revoke the key that was bound to that PC. The key's slot in your package becomes free
   (C-01). **Not available in the app yet:** the operation exists as `KeyRing::revoke`, which
   returns the PC to remove.
3. Mark that PC inactive in the device list, sign the list with the next serial and take it up.
   **Not available in the app yet:** the operations exist as `kotev_crypto::directory::sign`
   and `OrgDirectory::adopt`.
4. Rotate each open tender and name the PC as removed. **Not available in the app yet:** the
   operation exists as `WorkPackSync::rotate_key(workpack_id, actor, removed)`. The app refuses
   the rotation while the directory still lists the PC as active.
5. Sync. **Not available in the app yet:** the operation exists as `WorkPackSync::push`.
6. To give the person a replacement PC, follow [how to enrol a PC](enrol-a-pc.md).
7. If the lost PC held personal data, ask your data protection officer whether the loss must be
   reported under your country's law.

## If a key holder leaves

1. Ask the outgoing holder to hand over their Proven Set list and notes to the organisation's
   archive (UC-16).
2. Reassign the key to the successor. **Not available in the app yet:** the operation exists
   as `KeyRing::reassign`, which returns the PC to remove.
3. Enrol the successor's PC. Follow [how to enrol a PC](enrol-a-pc.md). Its steps mark the old
   PC inactive and rotate each tender.
4. On the successor's PC, import the Proven Set list.
5. On the old PC, uninstall KotevIQ and choose to destroy local data (**not available in the
   app yet**). If the old PC is not available, the organisation's offboarding policy must wipe
   it.

## Check that it worked

- On a remaining PC, the tender's key epoch went up by one after the sync.
- The successor's PC opens the tender with what the old PC wrote.
- If the old PC syncs again, the remaining PCs list its new events as refused.
