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

**Status.** Getting the keys back and re-pinning the new key are built and tested end to end. The
take-over is built in the fold, but the envelope does not yet read the recovery attestation, so a
take-over cannot pass from the new PC to the other PCs. **Until that lands, a lost or stolen
Authority PC cannot be replaced in a tender.** Do not run a pilot before it does. The screens are
not built either. A step that needs a screen says **not available in the app yet** and names the
function that does the work.

## If the old PC is still trusted

Use this when the Authority moves to a new PC and the old one still works and is under your
control.

1. Enrol the new PC under the Authority key. Follow [how to enrol a PC](enrol-a-pc.md).
2. On the old PC, pull each open tender, then write a hand-over to the new PC in each one. **Not
   available in the app yet:** the hand-over is an event the fold accepts from the sequencer.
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

Set the new PC's clock right. A wrong clock does not hold any event back, but the clock alert
(N-19) warns about it, and the take-over's time bounds the events it closes.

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
3. On the new PC, write a take-over in every open tender at once. Choose as the event to keep the
   last event of the old PC written before the loss. Two share holders attest each take-over with
   the rebuilt recovery key. **Not available yet:** the fold accepts an attested take-over, but
   the envelope does not yet read the attestation.
4. Sync the new PC, then each team PC.
5. If a share of the kit was exposed or a share holder has left, print a new kit. **Not
   available in the app yet.** A new kit covers only the keys granted after it. Keep the old
   shares until every tender opened before the change is closed.

## Check that it worked

- On a team PC, each tender shows the new PC as its sequencer.
- The sync report on each team PC lists no object as refused. If the old PC writes after the
  take-over, its events change nothing. That is the take-over working.
- Each tender reports the take-over as cutting the old PC's events after the one you kept.
- The audit log on each team PC has one `AuthorityKeyRePinned` entry.
