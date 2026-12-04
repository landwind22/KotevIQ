---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# A PC finds the creation by the name a first-key grant gives, and a file it cannot read does not hold a first key back

## Context and Problem Statement

This record follows
[ADR-0048](ADR-0048-a-granted-key-is-kept-only-when-its-epochs-first-event-commits-to-it-a-team-pc-proposes-the-take-over-and-the-succession-report-is-capped.md).
A PC keeps a granted first key only when the tender's creation opens with that key and commits to
it. To find the creation, the PC read the listed events one by one until the clear fields of one
claimed to be the creation. If the PC could not read one event file, the search stopped with an
error, and the PC refused the grant for as long as the file stayed. Anyone who can write the
shared folder could plant one file larger than any envelope under an event name. Then no PC
added later could open the tender. No PC can set that file aside, because no PC can read it. Also,
while a grant waited, each pull read the events again to find the creation.

The Work Pack's ID does not give the creation's name. The ID is a hash of the creating device and
the creation's content hash, and the name is a hash of those two and the ID. But the creating PC
signs the creation's content hash into each first-key grant that it issues. That hash, the
device that signed the grant and the ID give the name. Only the pair that made the ID hashes to
the ID, so no other pair can claim to be the creation. How does a PC find the creation without a
dependency on files that it cannot read?

## Considered Options

- Keep the search, and skip each file that the PC cannot read.
- Read the creation by the name that the grant gives when the creating PC issued the grant, and
  search in other cases.
- Also take the name from any other first-key grant in the listing that carries the creation's
  hash, and search only when no grant does.
- Make the Authority's PC put the creation's hash and the creating device into its own first-key
  grants.

## Decision Outcome

Chosen: the name from the grant that the PC checks, else from another first-key grant in the
listing, else a search that skips each file that the PC cannot read. The grant format did not
change. A new format changes the grant bytes that every PC and the hosted Work Pack check, and the
other grants already cover the case.

- **A first-key grant gives the creation's name.** A grant carries the creation's content hash
  when the creating PC issued it. When that hash and the grant's signer give the Work Pack's ID,
  they also give the creation's name, and the PC reads only that object. A grant from the
  Authority's PC carries no hash. Then the PC reads the other first-key grants in the listing,
  which are small, and takes the name from the first grant that gives the ID. It reads only the
  slots of devices in its directory and the recovery slot, so files planted under other grant
  names cost nothing. Usually a PC that
  the Authority lists after the tender opens gets its first key from the Authority's PC. The
  grants that the creating PC issued to the team at the start are still in the folder. So the PC
  reads those grants and the creation, and it does not read any other event twice.
- **Without a name, the PC searches and skips what it cannot read.** No grant in the listing
  gives the name when, for example, someone deleted the creating PC's grants and the Authority's
  PC granted the slots again. Then the PC searches the listed events as before. When the PC cannot
  read a file, or the file's clear fields do not claim to be the creation, the search continues.
  Only the creation's own name can claim to be the creation, so no other file can take its place.
- **A failed read of the creation itself still counts.** When the name is known and the PC cannot
  read the creation, the PC does not take the key and reports the grant with that read error, as
  before: a file too large to be any envelope is refused, so N-17 rises, and the grant is not set
  aside. When the name is not in the listing, the grant waits as `NO_COMMITMENT_YET`. What the
  creation says of the key is decided as in ADR-0048.

## Consequences

- Good, because a planted file that no PC can read or set aside does not hold back a first key.
- Good, because a PC that the Authority lists later reads the creation once to check its first
  key. It does not read every event before the creation a second time.
- Bad, because when the grant gives no name, the pull first reads the first-key grants in the
  listing. There is at most one for each device in the directory, and the recovery slot. Each one
  is smaller than 2 KiB.
- Kept: a file larger than any envelope under an event name is refused on each pull, and no PC can
  set it aside. The person who looks after the Work Pack must remove it.

## Confirmation

- In `crates/kotev-sync/tests/review_44.rs`, red on d518f48 and green now:
  `an_unreadable_or_junk_event_file_beside_the_creation_does_not_delay_a_first_key` (red: the
  grant was refused as `object too large`, the planted file's read error) and
  `the_pull_that_takes_a_first_key_from_the_authority_reads_the_creation_and_no_other_event_twice`
  (red: 10 event reads for 6 listed events, against 7; it now checks that each event is read
  once and the creation twice).
- New, green on both: `a_creation_no_pc_can_read_refuses_the_first_key_and_leaves_the_grant_in_place`.
- An independent review of the change ran three probes: a key of the Authority's PC's own making
  with no proof, a false proof or the real creation's hash copied, with the creating PC's grants
  present or deleted, is never kept; a file too large to read under the creation's own name is
  stuck as before; and planted grant names make the pull read more grants, which led to the
  directory bound above.
- ADR-0048's first-key tests pass with no change:
  `a_first_key_the_creation_does_not_commit_to_is_set_aside_and_granted_again` and
  `a_copy_of_the_creation_sealed_under_another_key_still_commits_to_the_real_first_key`.
- The red and green output is kept locally in `.audit/evidence/wl/`.
