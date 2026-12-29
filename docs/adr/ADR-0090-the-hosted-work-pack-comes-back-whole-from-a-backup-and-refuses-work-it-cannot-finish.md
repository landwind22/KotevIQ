---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The hosted Work Pack comes back whole from a backup, and refuses work it cannot finish

## Context and Problem Statement

The hosted Work Pack ([ADR-0056](ADR-0056-decentralized-work-pack-blob-storage-via-sia-sdk-behind-workpack-api.md)) had
code and tests, but nobody could run it for a client: no guide told an operator how to back it up, how to restore it, or
what to watch (gap G-20). Writing that guide showed that some of its steps would have failed:

- **A restore lost events for good.** After a restore, each PC puts back what the server lacks. The server took an event
  only from the PC that wrote it. The events of a PC that is gone since the backup never came back, although every other
  PC of the team held them.
- **A restore could hide objects.** The listing goes page by page by the time at which an object was stored. Many backup
  tools keep whole seconds. If more objects than one page got the same second, a PC never saw the rest.
- **A deleted tender came back** with the backup that still held it.
- **A few large uploads could use up the memory** of the server, which the system then stopped in the middle of its work.
- **An upload over a slow link always failed**, because each request had 120 seconds, whatever its size.
- **A full disk was found out by the first upload that failed halfway**, and a deletion then had no room for its marker.
- **Without `KOTEV_STORE` the program kept everything in memory** and lost it at the next start.

## Decision Outcome

1. **Any PC of the Work Pack may bring an event that any PC of it signed.** The server checks the author's signature and
   that the fields hash to the name, as before. So a name still holds one event only, which its author wrote. This changes
   one rule of ADR-0046. The registry lists the PCs that left a Work Pack as `former_device_ids`. They can send nothing.
   Their events count.
2. **The request signs the hash of its body** (`X-Kotev-Content-Sha256`), and the server compares it with the bytes that
   arrived. Before, the signature of an event's author was also the only proof of who sent the body. The server can now
   refuse a request by its header alone, before it reads up to 128 MiB.
3. **Stored times only grow.** The server gives each object a later time than every object of the Work Pack before it.
   Objects that a restore gave one time are still listed without a gap.
4. **A deletion marker is stronger than a folder.** At its start, the server deletes each Work Pack that has a marker, so a
   deletion that a crash cut short is finished. KotevIQ itself leaves no marker: it takes the sealed keys out and leaves
   the rest (ADR-0086). So after a restore each PC takes the keys of a deleted tender out again, at its first sync after
   a start, and the runbook has the operator check it.
5. **The server takes only work that it can finish:**
   - An upload states its length (`411` without it), and too large a body gets `413` before it is read.
   - Bodies over 1 MiB share 256 MiB of memory. One that finds no room waits for 20 seconds and then gets `503`, before
     its PC gives up on an answer. The server never holds up an event or a key for this.
   - A request has 120 seconds, and one more second for every 64 KiB that arrived. The length that it states gives it no
     time. If nothing arrives for 30 seconds, it ends with `408`. A download has the same limits, so a PC that reads a
     large file slowly or not at all holds no memory for long.
   - One PC has at most 8 requests at a time out of 32, and half of the memory. A request counts until the disk is done
     with it, also when the PC hangs up. So one stolen PC leaves the others half of the memory. Two can take all of it, and
     then large files wait until the Authority takes the PCs off the list.
   - The server looks again whether the PC is on the team when its upload has arrived.
   - With less than 512 MiB free, the server refuses uploads with `507`. It still reads and deletes.
   - When it is told to stop, it takes no new request and has 20 seconds for the ones that run.
6. **`/readyz` says whether an upload would be stored now.** `/healthz` only says that the program runs. A container
   manager restarts on that one, and a restart does not empty a disk.
7. **`KOTEV_STORE` has no default.** The program does not start without it.
8. **The gateway runs on the official nginx image**, version 1.30. Version 1.27 gets no fixes any more. On the day of this
   record the official image had 1.30.9, and the unprivileged variant had 1.30.6 from two months before. The image runs as
   UID 101 on a read-only filesystem, as before.

## Consequences

- Good, because after the loss of the server's disk one sync of one PC brings back every object that this PC holds, also
  the events of a PC that no longer exists.
- Good, because an operator learns of a full disk, a broken registry file or a storage fault from a number, before a client
  calls.
- Neutral, because PCs of a version before this one cannot use a server of this one, and the other way round. Nothing has
  been released.
- Bad, because an operator has to keep `former_device_ids` up to date by hand. Without the entry, the events of a PC that
  left stay away after a restore, and the PCs say that the server refused them.
- Bad, because a body is still held in memory as a whole. 256 MiB hold two uploads of the largest size at a time.
- Bad, because a restore can bring back recovery grants for an old kit. A grant does not name its kit, so no PC notices.
  The runbook has the Authority check the kit after each restore.
- Bad, because a PC sends its events in order. While a large section file finds no room, the later events of that PC wait
  too.
- Bad, because a restore is whole only when the PCs have synced. The Authority's PC grants the keys again, and each PC
  puts back the events and section versions that it holds. What only a lost PC held and no backup has is gone.

## Confirmation

- `adr_0090_after_a_restore_one_sync_brings_back_what_the_backup_lacks_also_from_a_pc_that_is_gone`.
- `adr_0090_a_member_puts_back_an_event_that_another_pc_of_the_tender_wrote`.
- `adr_0090_objects_that_a_restore_gave_one_time_are_still_listed_in_pages_without_a_gap`.
- `an_oversized_body_is_refused_before_it_is_read`, `an_upload_that_stalls_or_outlasts_its_time_is_cut_off`,
  `an_upload_over_a_slow_link_has_the_time_that_its_bytes_need`,
  `large_uploads_take_turns_for_the_memory_and_hold_up_no_small_request`,
  `a_reply_that_is_read_too_slowly_is_cut_off`,
  `a_reply_that_nobody_reads_is_cut_off_and_its_memory_is_free_again`,
  `requests_beyond_the_concurrency_limit_are_refused_at_once`,
  `a_request_counts_until_the_disk_is_done_also_when_the_client_hangs_up`,
  `a_pc_that_leaves_the_team_during_its_upload_stores_nothing` and
  `a_full_store_refuses_uploads_with_507_and_is_not_ready`.
- [How to operate the hosted Work Pack](../runbooks/operate-the-hosted-work-pack.md) records the restore that was tried in
  containers.
