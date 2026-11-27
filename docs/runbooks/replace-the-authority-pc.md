# How to replace the Authority's PC

Use this guide when the Authority's PC is lost, stolen or broken, or the Authority moves to a
new PC. At the end the new PC holds every tender key, each team PC trusts the new PC's key, and
the old PC can read nothing published afterwards.

The Authority's PC cannot be removed like any other PC, because it is the PC that removes the
others. The organisation gets its keys back with the recovery kit, and every key holder confirms
the new Authority key. [ADR-0013](../adr/ADR-0013-key-hierarchy-and-key-delivery.md) and
[ADR-0015](../adr/ADR-0015-enrol-a-pc-by-fingerprint.md) explain the design.

**Status.** The operations are built and tested end to end. The screens are not. A step that
needs a screen says **not available in the app yet** and names the function that does the work.

## Before you start

You need:

- two of the three people who hold a share of the recovery kit, each with their share;
- the new PC, with OS disk encryption on, KotevIQ installed and the Authority key activated
  with a licence for that PC;
- one team PC that is still enrolled;
- a phone call or a meeting with each key holder.

If the old PC is lost or stolen, tell your IT team first and ask them to lock or wipe it.

## Get the last directory the old PC signed

1. On the team PC, read aloud the code of the Authority key that PC has pinned. **Not
   available in the app yet:** the operation exists as `PinStore::pinned` and
   `VerifyingKey::fingerprint_code`.
2. On the new PC, load the newest directory from the Work Pack, or from the team PC, and check
   it against that code. **Not available in the app yet:** the operations exist as
   `directory::claimed_authority`, `VerifyingKey::has_fingerprint_code` and `directory::verify`.

## Take the tender keys back

1. Rebuild the recovery key from two shares. Follow
   [how to recover with the recovery kit](recover-with-the-recovery-kit.md).
2. On the new PC, write a new device list: the old Authority PC inactive, the new PC active
   under the Authority key, and a serial above the last one. Sign it with the new PC.
   **Not available in the app yet:** the operation exists as `kotev_crypto::directory::sign`.
3. On the new PC, pin its own key with that directory. **Not available in the app yet:** the
   operation exists as `OrgDirectory::enrol(directory_bytes, fingerprint_code, RePin::Refuse)`.
4. For each Work Pack, take back the keys with the recovery key and the old directory, then
   sync. **Not available in the app yet:** the operations exist as
   `WorkPackSync::recover_keys(workpack_id, recovery, granted_under)` and `WorkPackSync::pull`.
5. Check that each tender opens on the new PC with its whole history.

## Re-pin the new key on each team PC

Until a team PC is re-pinned, it reports the new directory as refused on every sync. That is
expected. It keeps working with the old directory.

1. On the new PC, read the code of the new Authority key aloud to the key holder.
2. On the team PC, import the new directory, type the code and confirm that the Authority key
   is being replaced. **Not available in the app yet:** the operation exists as
   `OrgDirectory::enrol(directory_bytes, fingerprint_code, RePin::Confirmed)`.
3. Repeat for each active key holder. The team PC writes the replacement to its audit log as
   `AuthorityKeyRePinned`.

## Cut the old PC off

1. On the new PC, rotate each open tender and name the old Authority PC as removed. **Not
   available in the app yet:** the operation exists as
   `WorkPackSync::rotate_key(workpack_id, actor, removed)`.
2. Sync the new PC, then each team PC.
3. If a share of the kit was exposed or a share holder has left, print a new kit. **Not
   available in the app yet.** A new kit covers only the keys granted after it. Keep the old
   shares until every tender opened before the change is closed.

## Check that it worked

- On a team PC, each tender's key epoch went up by one after the sync.
- The sync report on each team PC lists nothing as refused.
- The audit log on each team PC has one `AuthorityKeyRePinned` entry.
