# How to enrol a PC

Use this guide when a key holder's PC joins the organisation: a new key holder, or a successor
who takes over a key (UC-16). At the end the PC trusts the Authority's key and reads every open
tender.

The Authority and the key holder do this together, in person or on a phone call. The call is
part of the security: the key holder's PC accepts the Authority's key only after the two of you
compare a short code. [ADR-0015](../adr/ADR-0015-enrol-a-pc-by-fingerprint.md) explains why.

**Status.** The new PC's steps have a screen, **Enrol this PC**, which KotevIQ opens by itself
on a PC that is not enrolled ([ADR-0039](../adr/ADR-0039-enrol-a-new-pc-from-the-app.md)). The
Authority's steps have no screen yet. A step that needs one says **not available in the app
yet** and names the function that does the work.

## Before you start

You need:

- the new PC, with OS disk encryption on, KotevIQ installed and the key activated with a
  licence for that PC;
- the Authority at the Authority's PC;
- a way to talk that the Work Pack host does not carry, such as a phone call.

## Register the PC with the Authority

1. On the new PC, open KotevIQ. Under **1. Send this PC's keys to the Authority**, select
   **Copy the keys** and paste them into a message to the Authority. They are not secret. When
   the Authority adds the PC, read **This PC's code** aloud to them. Do not send the code with
   the keys.
2. On the Authority's PC, add the PC to the device list under its key. The keys are the
   `DevicePublic` of a directory entry, as JSON. Check that the code of the PC's signing key is
   the code the key holder reads aloud. If the PC replaces another, mark the old PC inactive in
   the same change. **Not available in the app yet:** the list is a
   `kotev_crypto::directory::Directory`, and the code is `VerifyingKey::fingerprint_code` of
   the entry's `ed25519_public`.
3. On the Authority's PC, sign the list with the next serial and take it up. **Not available
   in the app yet:** the operations exist as `kotev_crypto::directory::sign` and
   `OrgDirectory::adopt`.
4. Send the signed directory file to the key holder. Any channel will do. The file is not
   secret, and it also reaches every Work Pack on the Authority's next sync.

## Pin the Authority's key on the new PC

1. On the Authority's PC, read the code of the Authority's key aloud. The code is 32 letters
   and digits in groups of five. **Not available in the app yet:** the operation exists as
   `VerifyingKey::fingerprint_code`.
2. On the new PC, under **2. Pin the Authority's key**, choose the file in **Signed directory
   file** and type the code as you hear it in **The Authority's code**. Then select **Pin the
   Authority's key**. Do not copy the code from a message that came with the file. When the key
   is pinned, KotevIQ opens its home screen.
3. If the PC refuses, the screen gives the reason under **There is a problem**:
   - A typing error in the code: type the code again. Case, spaces and dashes do not matter.
   - The code does not match the directory's Authority key: stop. The file did not come from
     your Authority. Tell the Authority and your IT team.
   - The directory does not list this PC: ask the Authority to repeat the registration.
   - The file is not a signed device directory, or it changed after signing: ask the Authority
     to send the file again.
   - Another Authority key is already pinned: follow
     [how to replace the Authority's PC](replace-the-authority-pc.md). The screen never replaces
     a pinned key.

## Give the PC the tender keys

1. If the PC replaces another, sync the Authority's PC first, then rotate every open tender
   on it at once and name the old PC as removed. The rotation keeps exactly the old PC's events
   the Authority's PC holds, so what was not pulled before the rotation counts for nothing
   ([ADR-0032](../adr/ADR-0032-fold-a-tender-along-the-sequencers-spine.md)). The rotation
   grants the new PC every epoch. **Not available in the app yet:** the operation
   exists as `WorkPackSync::rotate_key(workpack_id, actor, removed)`.
2. If the PC is an addition and no PC leaves, grant it the keys in use on the Authority's PC.
   **Not available in the app yet:** the operation exists as
   `WorkPackSync::deliver_keys(workpack_id, latest_epoch)`.
3. Sync the Authority's PC, then the new PC. **Not available in the app yet:** the operations
   exist as `WorkPackSync::push` and `WorkPackSync::pull`.

## Check that it worked

- The new PC opens each tender with its whole history, including what the replaced PC wrote.
- The sync report on the new PC lists nothing as refused.
- On another team PC, after its next sync, the new PC's work appears. That PC took the new
  directory from the Work Pack by itself.
