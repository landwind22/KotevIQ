# How to delete a tender before its retention period ends

Use this guide when the client asks for a tender's Work Pack to be deleted at once (FR-88), before
the retention period after its close has run out. At the end the tender's keys are destroyed on
every PC and in the Work Pack, every PC has purged it, and only a tombstone with the Work Pack's name
and the time remains.

An early deletion cannot be undone. It needs two of the three people who hold a share of the
recovery kit, so that no single person and no stolen PC can delete a tender
([ADR-0031](../adr/ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md),
[ADR-0034](../adr/ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md)).
A deletion after the retention period needs none of this: the Authority's PC requests it by itself, and the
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

**Status.** Built and tested end to end across four PCs. The Operations screen has
**Delete this tender now** under **Keys and recovery**. The tender must already be closed: until
you record its outcome under **Outcomes of tenders**, the screen says so and shows no form.

## Before you start

- Get the client's request in writing, and check that the tender's Success Log entry exists if it
  was closed.
- Tell the client what stays. The PCs of the Authority and the Bid Manager keep one line about the
  tender: its name, buyer, country, outcome, reason and score. Counts of what the bid was weak in
  stay too, without words of the tender
  ([ADR-0077](../adr/ADR-0077-our-own-quality-and-the-buyers-verdict-are-learned-from-apart-by-counting-on-the-pc.md)).
- You need the Authority's PC, synced, and two share holders with their shares.

## Delete the tender

1. On the Authority's PC, sync the tender.
2. On the Operations screen, open **Delete this tender now**, type two share holders' shares and
   select **Delete this tender**. Check the name of the tender in the question and select **Delete this
   tender** again.
   The rebuilt recovery key attests the request and exists only for that call. Shares of another
   organisation's kit are refused before anything is written.
3. Sync the Authority's PC, then each team PC.

## Check that it worked

- On each PC, the tender is gone from the list and the app shows its tombstone.
- No PC holds a key of the tender any more.
- If a PC still shows the tender, it has not synced since the request. Sync it.
- With a shared folder, the `keys` folder of the tender is empty once every PC has synced
  (`fr_23_fr_88_a_deletion_leaves_no_sealed_key_of_the_tender_in_the_folder`). Each file there opens the tender for one
  PC. A file that stays belongs to a PC that has not synced. If that PC will not come back, mark it as no longer used on
  the Organisation screen and sync the Authority's PC.
- With the hosted service, ask the operator which files the tender still has under `keys`. One of a PC that never opened
  the tender stays. The operator takes that PC off the tender in the registry, and the next sync of the Authority's PC
  takes the file out
  (`fr_88_a_deletion_leaves_no_sealed_key_of_the_tender_on_the_hosted_service`).
- A PC that was away during the deletion and a later change of the recovery kit still deletes the tender at its next sync
  (`fr_88_a_pc_that_missed_an_early_deletion_and_a_change_of_the_kit_still_deletes`). A PC keeps the tender in these cases,
  if it was away all that time:
  - With the hosted service, a new Authority PC does not know of a tender that the lost one deleted before, and the kit
    was changed after that.
  - The deletion is older than the last 500 take-overs and early deletions of your organisation, and the kit was changed
    after that.
  - The Authority's PC could not save the deletion that it read, the app started again before it reached the Work Pack, and
    the kit was changed in between.

  Then delete the local data of the PC that kept the tender, and set it up again
  ([ADR-0091](../adr/ADR-0091-a-new-recovery-kit-vouches-for-what-the-earlier-ones-attested.md)).

## Delete the copies that KotevIQ cannot reach

Ask your IT team to delete these copies, or to say when each runs out by itself:

- the tender's folder in the recycle bin and in the version history of the shared folder, for example in SharePoint or
  OneDrive;
- the tender's folder in backups of the shared folder, or of the hosted service's store;
- each backup of a PC's `kotev.db`, the encrypted store of the app, that was made before the deletion. One tender cannot be
  taken out of it, so delete the whole copy.

Such a copy can hold a sealed key next to the encrypted files. Whoever also has a PC of the team from that time, or two
sheets of the recovery kit, can open it
([ADR-0086](../adr/ADR-0086-a-deletion-takes-the-sealed-keys-out-of-the-work-pack-too.md)).
