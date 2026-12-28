---
status: accepted
date: 2026-12-28
decision-makers: the client, in "Proposed Refinements and Clarifications", item 8. The details are by the engineering lead (an AI agent), and the client has not reviewed them.
---

# Our own quality and the buyer's verdict are learned from apart, by counting on the PC

## Context and Problem Statement

The client recommends "separating machine learning into two distinct but complementary mechanisms". Submission Quality
Learning "continuously learns from submission quality, identifies recurring weaknesses and strengthens the quality of
future bids". Winning History Intelligence "curates and analyses historical bidding outcomes using win/loss data entered
into the system at the end of each tender cycle".

Before this decision one list showed the words that came back in the debriefs of ten closed tenders (FR-51). It said
nothing about how the bids were made. The reason for a loss was free text, so nothing could count it, and it stayed on
the PC of the Authority.

A bidder closes few tenders a year. Three wins in four bids are compatible with a true share between 30% and 95%. A
model trained on that would repeat chance as if it were knowledge.

## Decision Outcome

1. **There are two mechanisms, and neither reads the other's data.** A good bid can lose on price, and a weak one can
   win. One verdict for both would hide each.
2. **Submission Quality Learning (FR-108) looks at each bid as it was released, whoever won.** It counts, for each
   department, eight weaknesses: no answer, not met, partly met, no evidence, expired evidence, met only by a reason of
   the Authority, text changed at the final gate, and AI output that was found wrong. The app folds the history of the
   tender up to its last release for that, so an addendum or a correction that comes later changes nothing. Only a flag
   on what the AI got wrong still counts when it comes later. The panel shows what came back in at least two of the last
   ten bids, whether it gets better, what the open bid has of it now, and what to do.
3. **A lead sees only the own department (C-11).** The PC of a lead keeps only that.
4. **Winning History Intelligence (FR-109) looks only at bids that were won or lost.** It compares the bids with
   something and those without it: the buyer, the country, the value, a readiness of 90%, an open gate, a requirement met
   by a reason, addenda, and a deadline that moved. The readiness and the gates are those of the release too, because
   that is the bid the buyer read, and the verdict can come months later. It also counts the reasons for a loss, and from
   the tenth debrief on the words that stand only in the debriefs of one side.
5. **Every share says how sure it is.** A comparison starts with the fifth decided bid and three bids on each side. A
   difference counts as clear only when the two 95% intervals of Wilson do not overlap. Any other is called a hint that
   may be chance.
6. **What the app does not know counts on neither side.** The Authority can add tenders from before the app was in use.
   Such an entry has no readiness and no gates. A correction replaces all of an entry, and a second tender with the name
   of another is refused, because nobody could tell the two apart. That holds for the tenders of the app too: entered
   again, one bid would count twice.
7. **The Authority picks the reason for a loss from a list.** It goes into the signed event that closes the tender, so
   every PC that runs the bid learns the same. The debrief and the hours stay on the PC of the Authority.
8. **It counts. No model is trained,** and nothing leaves the PC. What the panels say can be checked by hand.
9. **Both outlive the tender.** After the deletion of a tender (C-15) a PC of the Authority or the Bid Manager keeps the
   line in the archive: the name, the buyer, the country, the outcome, the reason and the score. The record of the
   quality holds counts and no words of the tender. While a PC holds the tender, both follow its history, also when a
   sync changes how it ended. The line is worked out again on each pass, and only what the Authority typed is carried
   over.
10. **Win themes quote only bids that were won.** They used to quote lost ones as well.

### Consequences

- Good: `fr_109_the_bid_manager_learns_from_the_outcome_too_and_it_outlives_the_tender` follows an outcome to the other
  PC and to the next tender, and `fr_108_a_lead_keeps_only_what_the_own_department_was_weak_in` checks what a lead keeps.
- Good: `fr_109_a_difference_is_clear_only_when_chance_can_hardly_explain_it` has the same difference with six bids and
  with twenty.
- Good: `fr_109_a_bid_counts_as_it_was_released_and_not_as_it_stood_on_the_day_of_the_verdict` changes a gate between the
  release and the verdict.
- Good: no training means that no closed tender can poison a model (`LLM05:2026`). A false entry can still mislead the
  counts. Only the Authority makes entries.
- Bad: with few bids nearly everything stays a hint. That is the truth about the data.
- Bad: comparing eight things finds one by chance now and then. The panel says "clear", and never "because".
- Bad: the archive line of a deleted tender is now on the PC of the Bid Manager too. The runbook for an early deletion
  says so.
- Good: `fr_108_a_release_counts_after_a_new_pc_of_the_authority_cut_what_the_lost_one_wrote` finds the release although
  events before it were removed.
- Bad: a bid that the app never saw released has no record of its quality.
- Bad: the line of a tender that was deleted before this version keeps the score of the day of the verdict, because its
  history is gone.

## Considered Options

- Fine-tune the local language model on won bids. Rejected. The texts belong to clients, a model can repeat them in
  another bid, and what it learned cannot be deleted with the tender (C-15).
- Train a classifier that predicts a win. Rejected for now. It needs far more decided bids than a bidder has, and it
  could not say why. The counts that this decision keeps are what such a model would need later.
- One score that mixes both. Rejected. The client asks for two, and a team can act on its own quality but not on the
  price of a competitor.
- Free text for the reason of a loss. Rejected. "Price", "too expensive" and "price_gap" count as three reasons.
