---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A release is one bid pack that the Authority saves, and a file section travels whole

## Context and Problem Statement

A release built the final Word file and kept it in the encrypted store. No screen handed it to anyone, so a
team could finish a bid and not submit it. Work on that gap found four more faults on the same path:

- **A Word or PDF section destroyed the bid.** A lead may publish any file. The release read each one as
  text, so the final document held its raw bytes.
- **A section that had not reached the PC was left out** of the release, and nobody was told.
- **The approval was signed before the file was stored.** A crash between the two left a released bid with no
  file, and a released bid cannot be released again.
- **The layout check read the compressed bytes of the oldest release** and could call that text clean. A
  downloaded Excel draft was named `.docx`, which Word refuses to open.

## Decision Outcome

1. **A release is one zip file, the bid pack.** `Bid.docx` holds the accepted insertions as tracked changes
   and the sections that are text. Each other section lies in the folder `Sections`, byte for byte as its
   owner published it, and `Bid.docx` names it. A text of more than 128 KiB also travels as a file.
2. **The signed approval names each file in the pack by its SHA-256.** Before the app hands out a pack, it
   compares the two and refuses a pack that differs.
3. **The Authority saves the pack through the save dialog of the operating system.** The core writes the
   file. The window learns only the file name, never the path or the content (C-19). The audit log records
   each save with the hash of the pack. The saved copy is not encrypted, and the screen says so.
4. **Only the PC that released the bid holds the pack.** On another PC of the Authority the screen says where
   it is. A release that a section owner sent back offers no pack.
5. **A draft that is missing on this PC stops the release.** The person syncs and tries again. The screen
   names the sections that have no published draft at all, and the Authority may still release without them.
6. **The pack is stored before the approval is signed.** A crash in between leaves an unused file, and the
   next release replaces it.
7. **The core names a draft after its content**, for the pack and for a download. The layout check reads only
   text, and names the sections that it cannot read.

### Consequences

- Good: `fr_36_the_authority_saves_the_released_bid_with_every_section_as_its_owner_published_it`,
  `fr_36_a_section_draft_that_has_not_reached_this_pc_stops_the_release` and
  `uc_10_a_release_the_owner_sent_back_offers_no_bid_pack_until_the_next_round` cover the path.
- Good: the `zip` crate was already in the lock file, under the updater. The app uses it without its
  compression libraries, because Word and PDF files are compressed already.
- Bad: the pack is not one finished document. A person still joins the Word sections in Word. The pack has no
  PDF, no compliance matrix and no assembly checklist, and it does not hold the evidence files.
- Bad: nobody has opened a pack in Word, and the save dialog has not been used on Windows.
- Bad: the words that KotevIQ writes in `Bid.docx` are English, whatever the language of the window.
