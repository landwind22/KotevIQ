---
status: accepted
date: 2026-12-27
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The people who run the bid steer its open work from the screens that show it

## Context and Problem Statement

The core had rules for four acts that no screen offered: moving a requirement to another section, setting an
internal milestone, and asking for or waiving a missing item. The screens showed the results of these acts
in the sample data, so the gap was easy to miss (G-28). It mattered most for requirements. The app sorts
them into sections by rules, and one that started in the wrong section stayed there.

## Decision Outcome

| Act | Who | Where |
|---|---|---|
| Move a requirement (FR-03) | The Authority and the Bid Manager | Readiness detail, under the matrix |
| Set or change a milestone (N-03) | The Authority | Readiness detail, beside the milestones |
| Mark a missing item as asked for (FR-15) | Whoever runs the bid, and the section's owner | Action Bucket, My section |
| Waive a missing item, with a reason (FR-15) | The Authority | Action Bucket |

1. **A requirement moves without the old claims.** Its status starts again, and the evidence that the first
   owner attached does not follow. The screen says so and names the new owner before it moves. This rule was
   in the core already.
2. **Only the Authority moves a requirement whose status they set** (C-10). A move drops the status, so the
   Bid Manager could have undone the Authority's decision with one, and the new owner could then have claimed
   the opposite. The fold refuses such an event, from any PC.
3. **Its open missing item follows it.** The item stayed with the first owner, who no longer saw the
   requirement but still got the reminders. The fold now gives it to the owner of the new section. No version
   of the app has ever written this event, so no stored tender changes.
4. **The requirements of a released bid stay where they are**, in the fold too. The new owner could not
   publish a draft for one ([ADR-0068](ADR-0068-each-owner-answers-a-release-and-one-section-sent-back-opens-the-bid-again.md)).
5. **Waiving closes the item and nothing else.** The requirement keeps its status, and a pass/fail gate stays
   open until it is met or the Authority sets its status with a reason. The owner reads the reason.
6. **A section owner sees what is missing in My section**, for the section's own requirements. Until now they
   could log an item there and not see it again.
7. **A milestone is typed on the clock of the tender**, lies in the future, and comes before the submission
   deadline. The app reminds the Authority one day before it and when it is due, inside KotevIQ. The calendar
   file holds it without its name (C-12).

### Consequences

- Good: `fr_03_a_requirement_in_the_wrong_section_moves_with_its_open_gap_and_without_the_old_claims`,
  `fr_15_the_owner_asks_for_a_missing_item_and_only_the_authority_waives_it` and
  `n_03_the_authority_sets_a_milestone_moves_it_and_is_reminded_of_the_new_day` run the acts on simulated PCs.
- Good: `c_10_only_the_authority_moves_a_requirement_whose_status_they_set` covers the refusal in the fold.
- Bad: requirements move one at a time.
- Bad: nothing tells the new owner that a requirement arrived. It shows in their section after a sync.
- Bad: "asked for" does not say whom somebody asked. Who marked it, and when, stands only in the audit log of
  that PC.
- Bad: a milestone can be changed and not deleted, because the core has no event for that. Only the Authority
  is reminded, because a milestone names no section.
- Bad: nobody has done this in the window of an installed app (G-08).
