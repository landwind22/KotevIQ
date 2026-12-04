# How to delete a tender before its retention period ends

Use this guide when the client asks for a tender's Work Pack to be deleted at once (FR-88), before
the retention period after its close has run out. At the end the tender's keys are destroyed on
every PC, every PC has purged it, and only a tombstone with the Work Pack's name and the time
remains.

An early deletion cannot be undone. It needs two of the three people who hold a share of the
recovery kit, so that no single person and no stolen PC can delete a tender
([ADR-0031](../adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md),
[ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md)).
A deletion after the retention period needs none of this: the Authority's PC requests it, and the
PC that created the tender confirms it by itself once its own clock says the tender is due. No
other PC's confirmation counts, so that a PC a thief lists cannot confirm
([ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).
Another PC that asks to confirm (`App::confirm_shred`) is told that only the PC that created the
tender confirms its deletion.
If the PC that created the tender is gone, or it was the Authority's PC, use this guide for that
tender once its retention period has run out.

After the Authority's PC was lost, a close or a retention request its thief wrote and dated before
the loss is cut by the take-over, as long as the event kept is the one a team PC that synced
before the loss proposed ([ADR-0048](../adr/ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md)). Keeping a later event keeps the thief's
request, and the PC that created the tender then confirms it once the organisation's retention
has passed. Do not keep a later event than the one proposed.

**Status.** Built and tested end to end across four PCs. The screens are not. A step that needs a
screen says **not available in the app yet** and names the function that does the work.

## Before you start

- Get the client's request in writing, and check that the tender's Success Log entry exists if it
  was closed.
- You need the Authority's PC, synced, and two share holders with their shares.

## Delete the tender

1. On the Authority's PC, sync the tender.
2. Request the early deletion with two share holders typing their shares. The rebuilt recovery
   key attests the request and exists only for that call. Shares of another organisation's kit
   are refused before anything is written. **Not available in the app yet:**
   `App::request_early_shred(workpack_id, shares)`.
3. Sync the Authority's PC, then each team PC.

## Check that it worked

- On each PC, the tender is gone from the list and the app shows its tombstone.
- No PC holds a key of the tender any more.
- If a PC still shows the tender, it has not synced since the request. Sync it.
