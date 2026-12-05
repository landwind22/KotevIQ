---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner asked for the fixes and has not reviewed this record.
---

# An entry of the wrong kind in the Work Pack folder is set aside, and one Work Pack that fails stops no other

## Context and Problem Statement

The adversarial review of ADR-0046 to ADR-0051 proved, as finding 4, that anyone who can write the
shared folder, with no key and no role, can stop sync with one entry of the wrong kind.

- **A folder at a key slot.** `FolderTransport::list` lists only plain files. A folder at
  `keys/2-{device_id}.json`, the name the next key grant takes, made the slot look empty. The
  Authority's PC put the grant there, `FolderTransport::put` met the folder and failed with
  `NOT_PLAIN`, and `WorkPackSync::deliver_keys` returned that error. The push stopped before the
  rotation, so the rotation and every event queued behind it never left the Authority's PC, and
  the team kept writing under the key the rotation was meant to retire. A folder at
  `directory/{serial}.json` did the same through `publish_directory`.
- **A file named like a Work Pack.** `discover` took any entry of the shared folder whose name
  parses as a Work Pack ID, a file included. A file with such a name, or a folder whose `keys`
  entry is a file, made `FolderTransport::list` fail with `NOT_PLAIN`, and `App::sync` returned on
  that error. Every sync on every PC failed. When the planted name sorted before a tender's, no PC
  pulled the tender. When it sorted after, the tender still arrived, but each round lost its
  report, its N-17, the clock check, the due retention confirmations and the time of the last
  sync.

How does the folder keep an entry of the wrong kind from stopping sync, and get the right object
written in its place?

## Considered Options

- Make `deliver_keys` and `App::sync` go on past these errors, and leave the folder as it is.
- List entries of the wrong kind, so that the round can see them and set them aside.
- Make the folder transport set aside an entry of the wrong kind where it writes, pass over one
  where it lists, and take only folders as Work Packs. Also make `deliver_keys` and `App::sync`
  go on past an error that one slot or one Work Pack raises.

## Decision Outcome

Chosen: the third option. The folder transport is the only layer that sees what kind of entry a
name holds. Only a plain file is ever an object, so the transport can repair without judging any
bytes. The first option alone lets the rotation leave, but the PC that the grant is for never gets
its key, because the folder at its slot stays. The second option puts a name in the listing that
holds no object, so `put_once` and `grant_missing` take the slot as filled and never write the
grant.

- **A put sets aside an entry of the wrong kind first.** Before `FolderTransport::put` makes the
  Work Pack's folder or a kind folder, it renames anything at that name that is not a folder, such
  as a file or a link. Before it links the object's file, it renames anything at that name that is
  not a plain file, such as a folder or a link. The new name starts with `.set-aside.`, in the same
  folder, as ADR-0042's set-aside does. An entry of the wrong kind has no bytes to be named by, so
  its new name carries the time and a counter, and it never takes the place of one set aside
  before. Then the put writes the object as before. A rename moves a link, never what the link
  points to.
- **A listing passes over a folder that something else replaced.** When the Work Pack's folder or
  a kind folder is a file or a link, `FolderTransport::list` treats it as missing, as it treats a
  deleted folder, and lists the other kinds. The PCs that hold the missing objects put them back
  (ADR-0042), and the first put sets the entry aside.
- **A Work Pack is a folder.** `discover` takes only the folders of the shared folder whose names
  are Work Pack IDs. No PC pulls or changes a file or a link with such a name.
- **One slot that cannot be written does not hold the event back.** `deliver_keys` stops the push
  only on an outage, `PortErrorKind::Unavailable`. When the operating system refuses to move an
  entry at a grant's or the directory's name, `put` fails with `NOT_PLAIN` and the push goes on.
  The other PCs take the rotation and its key. The Authority's PC tries the slot again on every
  pull and reports it as refused, so N-17 rises there. The PC that lacks its key reports
  `KEY_NOT_GRANTED`.
- **One Work Pack that fails does not stop the others.** `App::sync` records a pull that fails for
  a reason other than an outage in `SyncReport::failed`, by Work Pack, and pulls the rest.
  `SyncReport::raises_n_17` is true while any pull failed. The window's pass names the first such
  failure in `sync_status` as `last_pass.failure`, so the headless run still exits with a
  failure. The next round tries the Work Pack again.

An independent reviewer then attacked this fix and proved seven more ways through. Three are
closed here. The other four are in the consequences as limits.

- **A refusal inside a Work Pack is not an outage.** A folder writer on a share that carries
  permissions can leave a folder that no PC may enter. The transport reported that as the whole
  shared folder out of reach, so every PC showed itself offline for good. Now, when the operating
  system refuses this PC a folder inside a Work Pack, to enter it, list it, make it or write in
  it, the transport fails with `NO_ACCESS`, of kind `PortErrorKind::Denied`. The pull of that Work
  Pack fails, `App::sync` names it in `SyncReport::failed`, N-17 rises on that pass, and the other
  Work Packs are pulled. The shared folder itself out of reach is still an outage. A file that
  refuses to be read is still an outage, as ADR-0047 has it.
- **A temporary name carries the time.** A put wrote under `.kotev-{pid}-{counter}.tmp` before it
  linked the object into place. Whoever saw one such name could plant folders at the names that
  followed, and each put then failed as an outage. The name now also carries the time to the
  nanosecond.
- **A rename that loses to another PC is not an error.** When two PCs set one entry aside at the
  same moment, the second finds the entry gone. It now takes the name as clear and goes on, where
  it failed with `NOT_PLAIN`.

A second reviewer then attacked those three changes and proved two gaps in them. Both are closed
here.

- **The shared folder that refuses a new Work Pack's folder is still an outage.** The first form
  of `NO_ACCESS` also covered the Work Pack's own folder, which is made in the shared folder
  itself. A share mounted read-only then showed its objects as refused and raised N-17 on every
  pass. It is reported as offline again, and its objects wait.
- **A kind folder that is gone when it is read lists nothing.** A folder writer who moved a kind
  folder away and back in a loop made about one listing in fifty fail as an outage, so the PC
  showed itself offline on that pass. A listing that finds the folder gone between its check and
  its read now treats it as missing.

## Consequences

- Good, because a folder or a link at a key slot, a directory serial, an event or a section file
  no longer stops a push, and the PC that the object is for receives it.
- Good, because a file or a link where the Work Pack's folder or a kind folder belongs no longer
  stops a pull, and the next put there makes the folder again.
- Good, because a file in the shared folder that is named like a Work Pack is left alone.
- Good, because one Work Pack whose pull fails, for any reason, no longer hides the others from a
  PC, and its failure raises N-17 on every pass.
- Good, because nothing is deleted. Each entry that a PC moves stays in the folder for whoever
  looks after it. A PC moves only an entry that is not a plain file at an object's name, or not a
  folder at a folder's name, and no stored object is either.
- Bad, because the folder transport now reads the wall clock to name what it sets aside. No
  decision rests on that name.
- Bad, because when the operating system refuses to move an entry at an event's or a section
  file's name, the push still stops at that event with `NOT_PLAIN` in `PushReport::stopped`. The
  PC's later events build on that event. N-17 rises only after an hour, as for a Work Pack out of
  reach. Someone must remove the entry.
- Bad, because when the operating system refuses to move an entry at a grant slot, the PC that the
  slot is for goes without that key until someone removes the entry. That PC and the Authority's
  PC report it on every pull. If the slot is the recovery slot, the recovery kit cannot rebuild
  that epoch's key until then.
- Good, because a folder inside a Work Pack that refuses a PC is reported against that Work Pack
  on every pass, and no longer shows the whole shared folder as out of reach.
- Bad, because a kind folder that refuses a PC still stops the pull of that Work Pack's other
  objects on that PC. No PC moves such a folder aside, because it may hold valid objects. Someone
  must open it or remove it.
- Bad, because a link that is swapped in for a folder of the Work Pack between a PC's check and
  its read or write is followed. The reviewer made a PC read a file outside the Work Pack and
  write a temporary file and an event there. Each level is checked by its path and then used by
  its path. This was so before this change, and the rename this change adds has the same gap.
  What a PC reads that way must still pass its signature and its key, and a put never replaces a
  file. A set-aside through such a link can rename or remove a file there that has an object's
  name.
  Closing it needs the transport to open each folder once and work from that handle. C-19 holds
  only against a link that is there when the PC checks.
- Bad, because two PCs that repair one planted folder at the same moment can move each other's
  new folder aside, with the objects just written in it. Nothing is deleted, and the PCs that hold
  those objects put them back on their next pull (ADR-0042).
- Bad, because a file one byte over the limit of its kind, put in place of a key grant, still
  keeps that key from the PC that the grant is for. No PC reads it, so no PC sets it aside, and
  only the PC that lacks the key reports it. ADR-0051 admits this limit and this change does not
  close it.
- Bad, because this PC's events leave in one order for all its tenders. An event that cannot be
  uploaded holds back the later events of this PC, those of other tenders included.
- Bad, because while a folder writer keeps moving a folder of a Work Pack away and back, a put
  that meets the gap still fails as an outage on that pass. It clears when the moving stops.
- Bad, because the tests that close a folder run on Unix only, so `NO_ACCESS` has never run on
  Windows. There, a refusal that clears by itself, such as a folder that another program holds,
  would raise N-17 for one pass where it used to wait.
- Bad, because a file where a kind folder belongs in a folder that holds no tender is never
  reported. Nothing is lost there, and no PC writes to that kind.
- Bad, because `deliver_keys` is shared with the hosted transport. A grant or a directory that
  the hosted Work Pack refuses for a reason other than an outage no longer stops the push either.
  The slot is then reported on the pulls of the Authority's PC.
- Bad, because a PC that is not enrolled now reports each Work Pack it finds as a failed pull,
  and its report raises N-17, where its sync used to fail as a whole. Its window's pass names the
  same failure as before.

## Confirmation

- In `crates/kotev-sync/tests/review_54.rs`, red on 9cb5d88 and green now:
  `r54_a_folder_planted_at_the_next_key_slot_is_set_aside_and_the_pc_it_is_for_takes_its_key`
  (red: the push stopped with `NOT_PLAIN` and uploaded nothing),
  `r54_a_folder_planted_at_the_next_directory_serial_is_set_aside_and_every_pc_takes_that_directory`
  (red: the same, through `publish_directory`),
  `r54_a_file_where_the_keys_folder_belongs_stops_no_pull_and_the_keys_are_granted_again` (red:
  the pull failed with `NOT_PLAIN`) and
  `r54_a_name_the_folder_cannot_clear_holds_the_rotation_back_from_no_pc_and_is_reported_on_every_pull`
  (red: the push stopped with `NOT_PLAIN`).
- New, green now: `r54_two_entries_of_the_wrong_kind_set_aside_in_one_folder_are_both_kept`. It
  holds that a second entry set aside never takes the place of the first. It was written after
  the fix, and the mutation that gives every such entry one name turns it red.
- New, green now: `r54_an_outage_at_a_key_slot_still_holds_the_rotation_back`. It holds that an
  outage is the one failure at a slot that still stops the push. The mutation check found no test
  for that rule, and the mutation that lets an outage pass turns this test red.
- In `apps/desktop/src-tauri/tests/review_54.rs`, red on 9cb5d88 and green now:
  `r54_a_file_named_like_a_work_pack_is_not_one_and_stops_no_pc_whether_it_sorts_before_or_after_the_tender`
  and
  `r54_a_folder_whose_keys_entry_is_a_file_stops_no_pc_whether_it_sorts_before_or_after_the_tender`
  (red: 9 of 9 syncs failed with `NOT_PLAIN` for a name before the tender's and for a name after
  it, and with a name after it the Finance lead's PC still received the version), and
  `r54_one_work_pack_whose_pull_fails_stops_no_other_and_is_reported_on_every_pass` (red: the sync
  failed with the secret store's refusal).
- `c_19_a_hostile_listed_name_or_link_cannot_reach_outside_the_folder` now expects a put to move a
  link aside and write the object in its place. It still checks that nothing outside the folder is
  read, listed or written, and it now also places a file under an object's name outside the
  folder, which a listing that followed the link would show.
- For the independent review, in `crates/kotev-sync/tests/review_54.rs`:
  `r54_a_folder_of_the_work_pack_that_refuses_this_pc_is_a_refusal_and_not_an_outage`,
  `r54_entries_planted_at_the_temporary_names_that_would_follow_one_seen_stop_no_push` and
  `r54_two_pcs_that_set_one_entry_aside_at_once_both_find_the_name_clear`. In
  `apps/desktop/src-tauri/tests/review_54.rs`:
  `r54_a_folder_named_like_a_work_pack_that_refuses_every_pc_is_a_failed_pull_and_not_an_outage`.
  All four were red on the fix as first written. The tests that close a folder and the tests of
  a race run on Unix only. The test of the temporary names plants the names of the old form, so it
  shows that those no longer meet a put. It cannot show that the new names are hard to guess.
- For the second review: the first of those tests now also holds that a read-only shared folder
  is an outage, and `r54_a_kind_folder_that_is_moved_away_while_it_is_listed_is_no_outage` holds
  the listing.
- The red and green output, the reviewer's seven proofs and the mutation results are kept locally
  in `.audit/evidence/wn/`.
