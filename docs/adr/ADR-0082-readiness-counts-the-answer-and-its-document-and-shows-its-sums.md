---
status: accepted
date: 2026-12-29
decision-makers: the client and the repository owner chose to combine both models, with 80% as good and 90% as preferred. The details are by the engineering lead (an AI agent).
amended-by: ADR-0083
---

# Readiness counts the answer and its document, and shows its sums

## Context and Problem Statement

The client sent a compliance model and asked for "a mathematically generated formula that is both auditable and usable".
Their model scores the answer and its document apart, with weights of 1, 2 and 3. KotevIQ
([ADR-0006](ADR-0006-readiness-in-whole-numbers.md)) scored one status for each requirement, held a bid for every open
mandatory gate, and counted a met answer without its document as nothing.

Each model lacked something. The model of the client had no gates, so a high score could hide a missing bid bond.
KotevIQ could not tell a team that had done nothing from one that had answered and still looked for the certificate. It
also showed a score without the sum behind it.

## Decision Outcome

1. **The score of one requirement is `s = A × (1 + r × E) / (1 + r)`.** `A` is the answer: 1 when it is met, ½ when it
   is partly met, and 0 otherwise. `r` is 1 when the requirement needs a document. `E` is 1 when a document is attached
   and in date. So `s` is always 0, ¼, ½ or 1. The page [How readiness is counted](../reference/readiness-model.md) has
   the table and a worked example.
2. **The score of a bid is `R = Σ(w × s) / Σ(w)`,** over the requirements that apply. The weight `w` is 1 for a normal
   requirement, 2 for an important one and 3 for a critical one. The core sums whole numbers and rounds down once, as
   in ADR-0006. The dual rule of
   [ADR-0080](ADR-0080-the-gates-at-100-percent-and-the-rest-at-80-is-the-rule-of-a-new-bid.md) leaves the gates out of `R`.
3. **A bid may go out when four things hold:** every mandatory gate is fully met, no critical requirement stands at 0, no
   flag on the work of the AI is open, and `R` reaches the least score of the bid.
4. **At its least score, 80% by default, the bid is good. From 90% it is preferred.** The grade changes no permission.
   The app shows it on the desk, on the Readiness screen and above the release.
5. **People can change how a requirement counts, with a reason:** its importance, whether it needs a document, and whether
   it applies to this bid. The Bid Manager can do so, but only the Authority can free a gate of its document or leave
   it out. Nobody but the Authority changes what the Authority said, or how a requirement counts whose status the
   Authority set (C-10). The event `counting_ruled` keeps who, when and why. A document that nobody can get is missing.
   It does not make a requirement one that does not apply.
   - New words of a clause, from an addendum or a correction, keep its importance with who said it. Whether they apply and
     need a document, somebody has to read again.
   - A ruling on the old words can arrive after the new ones, from a PC that had not heard of them. It changes the
     importance. What somebody said of the new words stands, except that the Authority does not take over what a Bid
     Manager said. The clause is then in the bid as it reads, until somebody reads it again.
   - A clause that turns into a gate, by hand or by the list, keeps only its importance too. It is read as every other
     gate until the Authority says otherwise of the gate itself. It also counts when the gate is taken away again.
   - When only the importance of a ruling still stands, the app says so beside it.
   - A gate asks for a document. So a Bid Manager cannot make one of a clause that the Authority left out or freed of its
     document. The list of components is the word of the Authority, so it can.
   - Nobody is asked for what does not apply. Its missing documents and expiry alerts leave the lists, and no text or
     offered passage for it enters the bid.
6. **Every score can be checked by hand.** The Readiness screen shows the points reached, the points possible and six
   counts. Each saved score keeps the number of its formula, these counts, and what moved it since the last one: the
   work of the team, documents that expired, or a change in what counts. Two scores of different formulas are never
   compared, and the forecast uses only those of the present one.
   The alert about a new verdict does not compare them either.
7. **Within 2 points of the least score, the app says that the result is close.** One answer can then turn it over.
8. **The formula learns nothing.** No model of an AI sets a weight, a share or the least score.

### Consequences

- Good: `fr_95_a_critical_requirement_at_zero_holds_the_bid_whatever_the_score`, `fr_42_each_saved_score_says_what_moved_it_and_which_formula_made_it`
  and `fr_42_the_lines_of_authority_desk_add_up_to_the_scores_of_the_core` hold items 3 and 6.
- Good: a team sees the work that it has done. An answer whose document is still on its way counts half.
- Bad: "Met" can now be said without a document (C-04 had refused it). It closes no gate and counts half, and the line
  says "Claimed met with nothing attached".
- Bad: "Partly met" without a document fell from ½ to ¼. Scores saved before migration 28 carry model 1.
- Bad: the winning history keeps the score that a deleted tender had, and that can be one of formula 1. The app writes
  the line of every other tender again by the present formula.
- Bad: a PC with an older build refuses the event `counting_ruled` and a "met" without a document. KotevIQ has no
  published release yet, so PCs of one team need the same build, as with ADR-0080.
- Bad: a ruling holds everything that its author saw, and its last author and reason stand beside it. So an Authority who
  changes the importance of a format rule, on a PC that has not heard that it became a gate, frees that gate of its
  document. The trace of changes shows each step.
- Bad: the weights, the share of ½ for a document and the least score are judgements and not measurements. The score says
  how complete a bid is. It does not say how likely it is to win.

## Considered Options

- **The model of the client alone.** Rejected. It has no gates, and it calls a bid ready at 99%, which the owner replaced
  with 80% and 90%.
- **The old model of KotevIQ alone.** Rejected. It hides the state of the documents.
- **Multiply the answer by the document,** so that an answer without one counts 0. Rejected. It is the old model again.
- **A formula that learns its weights from past bids.** Rejected. There are too few bids to learn from, and nobody could
  check the result by hand.
