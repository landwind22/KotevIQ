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

**Status.** Every step is built and tested end to end across four PCs
([ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md)). The
screens are not. A step that needs a screen says **not available in the app yet** and names the
function that does the work.

## If the old PC is still trusted

Use this when the Authority moves to a new PC and the old one still works and is under your
control.

1. Enrol the new PC under the Authority key. Follow [how to enrol a PC](enrol-a-pc.md).
2. On the old PC, pull each open tender, then write a hand-over to the new PC in each one. **Not
   available in the app yet:** the operation exists as `App::hand_over(workpack_id, to)`.
3. Sync the old PC, then the new PC. The new PC is now each tender's sequencer.
4. Retire the old PC as [how to respond when a laptop is lost or a key holder leaves](lost-or-departed-laptop.md)
   describes for a departing key holder.

No recovery kit is needed for a hand-over.

## If the old PC is lost or stolen

### Before you start

You need:

- two of the three people who hold a share of the recovery kit, each with their share;
- the new PC, with OS disk encryption on, KotevIQ installed, the Authority key activated
  with a licence for that PC, and its clock set right;
- one team PC that is still enrolled;
- a phone call or a meeting with each key holder.

Set the new PC's clock right. A wrong clock does not hold any event back, but the take-over's
time bounds the events it closes. The clock alert (N-19) warns about it on this PC, and on
every team PC once this PC, as the Authority, writes more than ten minutes ahead or more than a
day behind. After any restart,
the new PC must sync once before it can write: it is now the sequencer.

Agree with the other people who could take over that only this PC does. Two take-overs at once
are both reported, and the one with the smaller name wins.

If the old PC is lost or stolen, tell your IT team first and ask them to lock or wipe it.

### Get the last directory the old PC signed

1. On the team PC, read aloud the code of the Authority key that PC has pinned. **Not
   available in the app yet:** the operation exists as `PinStore::pinned` and
   `VerifyingKey::fingerprint_code`.
2. On the new PC, load the newest directory from the Work Pack, or from the team PC, and check
   it against that code. **Not available in the app yet:** the operations exist as
   `directory::claimed_authority`, `VerifyingKey::has_fingerprint_code` and `directory::verify`.

### Take the tender keys back

1. Rebuild the recovery key from two shares. Follow
   [how to recover with the recovery kit](recover-with-the-recovery-kit.md).
2. On the new PC, write a new device list: the old Authority PC inactive, the new PC active
   under the Authority key, and a serial above the last one. Sign it with the new PC. The
   signing refuses a list with more active devices than your package has keys (C-01).
   **Not available in the app yet:** the operation exists as `kotev_crypto::directory::sign`.
3. On the new PC, pin its own key with that directory. **Not available in the app yet:** the
   operation exists as `OrgDirectory::enrol(directory_bytes, fingerprint_code, RePin::Refuse)`.
4. For each Work Pack, take back the keys with the recovery key and the old directory, then
   sync. **Not available in the app yet:** the operations exist as
   `WorkPackSync::recover_keys(workpack_id, recovery, granted_under)` and `WorkPackSync::pull`.
5. Check that each tender opens on the new PC with its whole history.

### Re-pin the new key on each team PC

Until a team PC is re-pinned, it reports the new directory as refused on every sync. That is
expected. It keeps working with the old directory, in which the old PC is still the Authority.

1. On the new PC, read the code of the new Authority key aloud to the key holder.
2. On the team PC, import the new directory, type the code and confirm that the Authority key
   is being replaced. **Not available in the app yet:** the operation exists as
   `OrgDirectory::enrol(directory_bytes, fingerprint_code, RePin::Confirmed)`.
3. Repeat for each active key holder. The team PC writes the replacement to its audit log as
   `AuthorityKeyRePinned`.

### Take over each tender

Do these steps as soon as the last team PC is re-pinned.

1. Find out when the old PC was lost or stolen. The take-over keeps the old PC's events written
   before that time, and nothing after it.
2. On the new PC, pull each open tender, so the new PC holds the old PC's last events.
3. On the new PC, for each open tender, ask the app which event of the old PC to keep: the last
   one written before the time of the loss. Check it with the person who knows when the PC was
   lost. **Not available in the app yet:** `App::proposed_keep(workpack_id, from, lost_at)`.
   Take over from the PC that is the sequencer now, as this PC sees it, but keep the lost PC's
   last event before the loss. If the thief handed the role to another Authority device it
   listed, or rotated this PC out of the tender, the take-over still cuts back to that event:
   every device that held the role after it is removed, and everything they wrote after it
   counts for nothing ([ADR-0041](../adr/ADR-0041-a-take-over-cuts-back-to-the-kept-event-and-a-sequencer-can-re-anchor.md)).
4. On the new PC, write a take-over in every open tender at once, with two share holders typing
   their shares. The rebuilt recovery key attests each take-over and exists only for that call.
   **Not available in the app yet:** `App::take_over(workpack_id, from, keep, shares)`.
5. Sync the new PC, then each team PC. Then rotate each tender's key on the new PC, naming no
   device: the take-over already removed the old PC, and the rotation stops it reading anything
   new.
6. If a share of the kit was exposed or a share holder has left, you cannot change the kit yet.
   The recovery key is fixed in the directory so that a thief cannot swap it, and changing it is
   not built. One share alone rebuilds nothing, so keep the remaining shares safe and record the
   exposure.

## If the Authority's own PC was restored from a backup

Use this when the Authority's PC is not lost but was restored from a backup, and its last own
event was lost everywhere: no PC and no folder holds it. The PC then refuses to write, because
writing would fork its own history.

1. Make sure no other copy of the PC's last event exists: sync every team PC and check the
   shared folder. If one turns up, sync this PC and stop; it can write again.
2. On the Authority's PC, re-anchor each tender with two share holders typing their shares. The
   PC stays the sequencer, and its lost event changes nothing if it turns up later.
   **Not available in the app yet:** the operation exists as `WorkPackSync::reanchor`.
3. Sync the Authority's PC, then each team PC.

## Check that it worked

- On a team PC, each tender shows the new PC as its sequencer.
- The sync report on each team PC lists no object as refused. If the old PC writes after the
  take-over, its events change nothing. That is the take-over working.
- Each tender reports the take-over as cutting the old PC's events after the one you kept.
- The audit log on each team PC has one `AuthorityKeyRePinned` entry.
