---
status: accepted
date: 2026-12-28
decision-makers: the client, in "Proposed Refinements and Clarifications", item 1. The details are by the engineering lead (an AI agent), and the client has not reviewed them.
---

# The Bid Manager can offer a passage from the own files, and a draft rests on it first

## Context and Problem Statement

The client asks for "broadly similar functionalities across both the Bid Manager and Authority Desk dashboards. In
certain instances, the Bid Manager may hold more valuable or relevant documents than the designated Authority figure."

ADR-0073 gave both the same screens and tools. The documents stayed apart. Each PC searches only its own files, and a
draft for Final Polish was written only from the files of the Authority. A better certificate on the PC of the Bid
Manager reached the bid only by email, and then the app could not say where the text came from.

C-19 keeps source files, their names and their text out of every synced event. That must stay true.

## Decision Outcome

1. **The Bid Manager offers one passage at a time (FR-110).** The search of past bids has a button on each passage. The
   Bid Manager picks the requirement that it answers and can add a note. Nothing goes by itself, and no whole file goes.
2. **Only the PC of the Authority can open it.** The PC of the Bid Manager writes one signed file for each tender into
   the shared folder. Its content is sealed with the key of the tender and then to the key of the PC of the Authority.
   A lead's PC reads nothing of it (C-11).
3. **It is no event.** An event goes to every PC and stays for ever, and C-19 forbids passages and file names in it. The
   audit log of the Bid Manager's PC says that a passage was offered or taken back, and for which requirement. It never
   holds the name of the document.
4. **A draft rests on the offered passages first,** then on the files of the Authority. A person chose them for this
   requirement, and a search did not. All checks of Final Polish stay, and the Authority still decides on every text
   (C-09, C-10). The source and the trace of changes name the person who offered it. A draft reads three passages. When
   the Authority's own files hold one that nobody offered and that fits, it keeps one of the three places, so offered
   passages that miss the point cannot hide it.
5. **Only what can prove something is offered.** The app refuses a passage from a tender document, and one from a
   document that does not name the organisation once the names are known (ADR-0071). It also refuses more than 100
   passages for a tender, and any after the release. Each offer says which names its document was searched for, and the
   answer counts for these names only. So when the Authority enters or corrects the names later, no draft rests on the
   passage until the PC of the Bid Manager has searched the document again, on its next pass. A document that left the
   index proves nothing until it is back. Neither does one that became part of a tender after it was offered. The Bid
   Manager can also offer the same words from a better document, which then takes the place of the first one.
6. **The Bid Manager can take an offer back.** The PC of the Authority accepts only a newer list, so an old copy of the
   file brings nothing back. A draft that nobody decided on then says that its source is gone. A text that the Authority
   accepted stays, with its source in the trace. While a change of the Bid Manager is not in the shared folder yet, the
   screen says so. Without such a change it says nothing, also when the folder is out of reach.
7. **A PC that is no longer in use offers nothing.** When the Authority marks a PC inactive or withdraws its key, what
   it offered stops counting at once, also when the update of the directory failed after that. A PC that has lost its
   key ring cannot tell who was withdrawn, so no offer counts there until it is back. A Bid Manager with a new PC offers
   the passages again. On the hosted service, offered passages travel as signed, double-sealed immutable objects inside
   the Work Pack so updates and withdrawals reach the Authority on its next pull.
8. **An offer follows its requirement.** When an addendum or a correction replaces the requirement, the offer stands
   beside the new one, and the same passage cannot be offered twice for it.
9. **After a restore from a backup, both PCs show what the backup holds.** The PC of the Bid Manager cannot open what it
   wrote after the backup, because the file is sealed to the Authority. So it writes the list that it knows as the latest
   one. It does the same whenever its file is gone from the folder or was changed. The Bid Manager offers what is missing
   again.
10. **A deleted tender leaves none of it (C-15).** Each PC deletes the passages with the tender, and the next pass of any
    PC deletes the file. The key of the tender is gone too, so a copy of the file cannot be opened.

### Consequences

- Good: `fr_110_what_the_bid_manager_offers_reaches_the_authority_and_nobody_else` reads the file in the shared folder
  and finds neither the name of the document nor its words.
- Good: `fr_110_a_draft_rests_on_the_passage_that_the_bid_manager_offers_first_and_says_who_offered_it` follows a
  passage into a draft and into the trace.
- Good: `fr_110_a_perfect_file_from_anybody_but_a_bid_managers_pc_is_not_taken_in` seals a list with the key that a
  lead holds, and the PC of the Authority refuses it. `fr_110_a_pc_that_is_no_longer_in_use_offers_nothing` does the same
  for a stolen PC.
- Good: `fr_110_a_pc_that_comes_back_from_a_backup_and_the_authority_show_the_same_passages` and
  `fr_110_a_change_that_did_not_reach_the_shared_folder_says_so_until_it_does` keep the two PCs from telling different
  stories.
- Good: the hosted service carries offered passages, alert addresses, standby PC choices, standby delivery credentials,
  and sealed reminder attempts as signed immutable Work Pack objects (gap G-36, closed).
- Bad: wiping the index of past bids does not take an offer back. The Bid Manager takes it back on the screen.
- Bad: once the Authority enters or corrects the names of the organisation, a passage that was offered before counts as "not known"
  until the PC of the Bid Manager has made its next pass.
- Bad: the Authority reads the passage and not the file. For the page around it, the Authority asks the Bid Manager.

## Considered Options

- Put the passage into a signed event. Rejected. Every PC would get it, and C-19 forbids it.
- Share the index of the Bid Manager with the Authority. Rejected. The files hold bids for other clients, and nobody
  would choose what leaves the PC.
- Let the Bid Manager attach whole files. Rejected for now. A file holds more than its passage, and an attached file
  would need a check for the names of others on every page.
- Let the Bid Manager write drafts and accept them. Rejected. Only the Authority decides what goes into the bid (C-10).
