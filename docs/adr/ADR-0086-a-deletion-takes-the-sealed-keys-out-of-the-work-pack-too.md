---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A deletion takes the sealed keys out of the Work Pack too

## Context and Problem Statement

KotevIQ deletes a tender by destroying its keys (FR-23, FR-88). Each PC destroyed its own copy of the keys and removed the
tender. A review on 29 December 2026 found two faults:

- **The sealed copies stayed.** The Work Pack holds each key once more for each PC and once for the recovery kit, sealed
  to that PC or that kit (a grant). They stayed beside the encrypted files. Whoever had a PC of the team, or two sheets of
  the kit, could open a tender that the app called deleted. The screen said that not even the kit could.
- **Two shares of the kit could do nothing.** When a retention request already waited for its confirmation, an early
  deletion wrote nothing and reported success. That is the state in which the
  [runbook](../runbooks/delete-a-tender-early.md) sends a person there: the PC that opened the tender is gone, so
  nobody can confirm the request.

NIST SP 800-88 Rev. 2, section 3.2.3, says that the data can no longer be decrypted once the keys *or their wrapped
versions* are sanitised, and that a key which still exists elsewhere may be used to recover the data. It cites
ISO/IEC 27040: all copies of the key must be able to be sanitised
([SP 800-88 Rev. 2](https://csrc.nist.gov/pubs/sp/800/88/r2/final)).

## Considered Options

- Each PC takes out its own grant, once it has read the deletion. The Authority's PC takes out the rest.
- The Authority's PC takes out every grant at once.
- The Authority's PC deletes the whole Work Pack.

## Decision Outcome

Chosen option: each PC takes out its own.

1. **After a PC has removed the tender, it destroys its own grants**, for every key epoch. The Authority's PC also destroys
   those of the recovery kit, and those of PCs that the directory no longer lists as active. `Transport::destroy`
   leaves no copy (ADR-0085).
   In a shared folder each PC also deletes every other file beside the sealed keys: those that were set aside, those that
   a cut-off write left under a temporary name, and the conflict copies of a sync client.
   It lists and deletes in one folder that it holds open, so nobody can put a link in its place and cost the PC the files
   that the link points to.
2. **The tender stays on the PC's list until no grant is left**, and no file of the tender on this PC either. Each PC lists
   the Work Pack again to see that, because a transport says nothing of an object that changed under it. Each sync goes
   on with the tender. An active PC takes out its
   own grant only after it has read the deletion, so nobody stops looking before every active PC has read it. When a
   backup or a sync client brings sealed keys back into the folder later, the next sync takes them out again.
3. **A pull reads the events before it puts missing grants back.** It used to do that first, so a PC that was about to read
   the deletion sealed the keys for everybody once more.
4. **The encrypted events stay.** A PC that was away, or that was restored from a backup, reads the deletion from them.
5. **The hosted service lets the Authority's PC take out a grant of a PC that the registry does not list** for that Work
   Pack. That PC cannot ask for it itself. There the Authority's PC asks for every grant, and the service refuses those
   of the PCs that it lists. Once after each start a PC also asks for its share of every tender that it deleted, because
   the service shows a PC no Work Pack that it does not name. The service notes the stored copy for deletion in the step
   that takes the grant's name out, so a crash leaves no copy that nothing names.
6. **Two shares of the kit always delete.** Only a deletion that is already final makes the request superfluous.

The Authority's PC does not take out the grant of an active PC, because a PC that never had the latest key needs its grant
to read the deletion, and would keep the tender for ever. The whole Work Pack is not deleted, because a PC that was
restored from a backup would then put its old copy back and never hear of the deletion.

## Consequences

- Good, because after a deletion the encrypted files open with nothing that KotevIQ holds.
- Good, because a tender whose creator is gone can be deleted.
- Bad, because the grant of a PC that never syncs again stays until the Authority marks that PC as no longer used. The
  runbook says so.
- Bad, because on the hosted service a PC that is listed for the tender and never joined it does not read the deletion.
  Its grant stays until the operator takes that PC off the tender in the registry.
- Bad, because the app cannot reach copies outside the Work Pack: the recycle bin and the version history of a shared
  folder, and backups. NIST asks for a separate rule for those. The runbook names them, and the question before the
  deletion says that backups are not changed.
- Bad, because a PC restored from a backup that is older than the last change of the tender's key cannot read the
  deletion. It reports that it lacks a key, and as the Authority's PC or the tender's creator it seals the older keys
  again. The person deletes the local data of that PC and sets it up again.
- Bad, because the encrypted files stay and take up room.

## Confirmation

- `fr_23_fr_88_a_deletion_leaves_no_sealed_key_of_the_tender_in_the_folder` has one PC away and one that left.
- `fr_88_two_shares_delete_a_tender_whose_retention_request_nobody_confirms`.
- `fr_88_a_deletion_leaves_no_sealed_key_of_the_tender_on_the_hosted_service`.
- `adr_0086_a_sealed_key_that_is_still_there_is_not_reported_as_gone`,
  `fr_88_a_release_file_that_could_not_be_deleted_goes_with_a_later_sync`,
  `fr_88_what_keeps_a_sealed_key_in_the_folder_is_reported` and, for the hosted service,
  `adr_0086_a_crash_before_the_unpin_leaves_no_sealed_key_that_nothing_names`.
- `adr_0086_the_authoritys_pc_takes_out_a_grant_of_a_pc_that_the_registry_no_longer_lists` (hosted service).
