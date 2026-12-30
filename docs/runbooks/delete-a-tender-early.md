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
  (`fr_88_a_pc_that_missed_an_early_deletion_and_a_change_of_the_kit_still_deletes`).
- Sync a PC that was restored from a backup. It cannot read the deletion when the backup is older than the last change of
  the tender's key and the PC's sealed key is gone from the Work Pack, because the PC had already deleted the tender once.
  It then still reports after the sync that it lacks a key, and no further sync changes that. The Authority's PC and the
  PC that created the tender also put sealed keys of the tender back
  ([ADR-0086](../adr/ADR-0086-a-deletion-takes-the-sealed-keys-out-of-the-work-pack-too.md)). Set that PC up again, as
  below.
- A PC that was away all the time keeps the tender in these cases
  ([ADR-0091](../adr/ADR-0091-a-new-recovery-kit-vouches-for-what-the-earlier-ones-attested.md)). Set it up again too:
  - With the hosted service, a new Authority PC does not know of a tender that the lost one deleted before, and the kit
    was changed after that.
  - The deletion is older than the last 500 take-overs and early deletions of your organisation, and the kit was changed
    after that.
  - The Authority's PC could not save the deletion that it read, the app started again before it reached the Work Pack, and
    the kit was changed in between.

### Set up a PC again that kept the tender

This deletes what the PC holds of every tender, and not only of the deleted one. A sync brings back only what is in the
Work Packs of the tenders. What KotevIQ keeps on one PC alone is lost, for example the audit log and the decisions
on suggestions ([the data model](../architecture/data-model.md) lists it under "Local only").

The PC comes back as a new PC. So KotevIQ no longer deletes the tenders that it created by itself after their retention
period: each of them then needs this guide and two share holders
([ADR-0044](../adr/ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).
Agree on that with the share holders before you go on.

Do not use these steps for the Authority's PC. A PC without its local data cannot hand its role over. Follow
[the guide to replace it](replace-the-authority-pc.md), which hands the role over first and wipes the old PC after that.

1. Save each draft that nobody has sent, and sync the PC. Go on when the top of the screen no longer shows **Changes that
   wait on this PC**. Nobody else has those changes, and the next step loses them
   (`uc_13_changes_that_never_reached_the_work_pack_are_told_before_the_local_data_is_destroyed`).
2. Destroy its local data. [The guide for a departed laptop](lost-or-departed-laptop.md#if-a-key-holder-leaves) shows
   where, in step 6.
3. On the Organisation screen, check that the old entry of the PC is marked as no longer used. With the hosted service,
   also ask the operator to take the old entry off every tender in the registry. The service keeps the sealed key of each
   PC that the registry lists.
4. [Enrol the PC](enrol-a-pc.md) again. With the hosted service, ask the operator to add the new PC to the registry, and
   to each tender that it needs, before its first sync. The service refuses every PC that the registry does not list.
5. Sync the Authority's PC. It takes the sealed keys of the old entry out of the Work Pack.

## Delete the copies that KotevIQ cannot reach

Ask your IT team to delete these copies, or to say when each runs out by itself:

- the tender's folder in the recycle bin and in the version history of the shared folder, for example in SharePoint or
  OneDrive;
- the tender's folder in backups of the shared folder, or of the hosted service's store. A hosted service that stores on Sia
  has no such folder: there it is each backup of `sia-index.sqlite` and of the bucket that was made before Sia let go of the
  last sealed key of the tender, and the whole copy. First check that the service has no file of the tender under `keys`
  any more, as above. Only then look at `kotev_workpack_sia_pending_unpins` in its metrics. It counts what still waits
  because Sia did not answer. Every backup counts that was made before you saw a 0 there after that check. A 0 from before
  the check says nothing, because a PC that was away can still have had its key there. When the number is missing, the
  service could not count, so ask again;
- each backup of a PC's `kotev.db`, the encrypted store of the app, and of the `kotev.db-wal` beside it, that was made
  before that PC deleted the tender. A PC that was away deletes it only at its next sync. One tender cannot be taken out of
  the store, so delete the whole copy;
- each bid pack that somebody saved from the app, wherever they put it, and the backups of those places. It is an ordinary
  file and nothing seals it. KotevIQ does not know where it is, and it never runs out by itself. If your organisation has
  to keep the bid that it handed in, write down where the one copy is and until when it stays.

Such a copy can hold a sealed key next to the encrypted files. Whoever also has a PC of the team from that time, or two
sheets of the recovery kit, can open it
([ADR-0086](../adr/ADR-0086-a-deletion-takes-the-sealed-keys-out-of-the-work-pack-too.md)).
