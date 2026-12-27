---
status: accepted
date: 2026-12-27
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# Each owner answers a release, and one section sent back opens the bid again

## Context and Problem Statement

After a release, the app asked each section owner to review it (N-11). It gave them no way to answer. The
rules in the core already let an owner accept a release or send it back, and a release sent back opened the
tender again (UC-10). Nothing in the app wrote that answer, so a mistake found after the release stayed in
the bid, and the request to review never went away.

## Decision Outcome

1. **The owner answers in My section.** The panel names the draft that the bid pack holds, and offers two
   answers: accept the release, or send it back. Sending it back asks for confirmation, because it opens the
   bid for every section and the bid pack of that round no longer counts.
2. **An answer belongs to the release that the owner looked at.** The window sends the ID of that release.
   The core refuses an answer to an older round, to a bid that is open again, or for the section of another
   key. The same answer given twice is recorded once.
3. **An owner who accepted can still send the release back**, until the Authority records an outcome.
4. **The core takes no new draft while a release stands.** The section screen says so before the owner picks
   a file. After a release is sent back, every owner can publish again, and the next release is the next
   round.
5. **The Authority sees every answer.** Final Polish lists who has accepted and who has not answered. The
   Authority Desk, which the Bid Manager reads too, says who sent a release back and whether their new draft
   has arrived. An owner sees only their own answer, and that a round was sent back, not by whom (C-11).
6. **Missing answers do not stop the Authority.** The screen advises waiting for them. It does not lock the
   bid pack, because an owner who cannot be reached must not make the team miss a deadline.
7. **The request to review goes away** when the owner has answered or the round no longer stands.
8. **A screen left open may ask the core only for what does not count as activity.** Final Polish reads the
   desk every 30 seconds, so an Authority who has it open learns that the round came back. My section reads
   nothing by itself. Its commands move the idle limit, and a PC left alone would never lock (FR-74).

### Consequences

- Good: `uc_10_a_mistake_found_after_the_release_goes_back_and_the_next_round_carries_the_correction` runs
  the whole path on simulated PCs. The bid pack of round 2 holds the corrected draft.
- Good: `uc_10_c_11_an_owner_answers_only_for_their_own_section_and_only_for_the_round_they_saw` covers the
  refusals.
- Good: `apps/desktop/src/app/idle.test.tsx` leaves each screen open for five minutes and fails when one asks
  for anything that counts as activity.
- Bad: an owner who has My section open sees a new release only after they press Sync or open the screen
  again.
- Bad: the answer carries no reason. The Authority has to ask the owner what has to change.
- Bad: the app does not know when the bid went to the buyer. It learns that only with the outcome. Until then
  an owner can send back a bid that has already left. The confirmation warns them.
- Bad: a copy of the bid pack that somebody saved earlier stays where it is, with the mistake in it.
- Bad: the Authority learns of a release sent back from the two screens, after a sync. No reminder, email or
  text message tells them.
- Bad: an insertion that the Authority accepted in Final Polish stays accepted in the next round, and no
  screen takes it out. Standard builds have no insertions yet ([G-02](../production-gaps.md)).
- Bad: nobody has done this in the window of an installed app (G-08).
