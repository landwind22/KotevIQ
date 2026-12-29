---
status: accepted
date: 2026-12-29
decision-makers: repository owner
---

# A bid is ready from 90%, and good from 80%

## Context and Problem Statement

[ADR-0080](ADR-0080-the-gates-at-100-percent-and-the-rest-at-80-is-the-rule-of-a-new-bid.md) let a bid go out from 80%
beside its closed gates. [ADR-0082](ADR-0082-readiness-counts-the-answer-and-its-document-and-shows-its-sums.md) called
such a bid good and one from 90% preferred, and the grade changed no permission. The owner has now said what the two
levels mean: "ready to go/submit is >=90%", and 80% is good.

## Decision Outcome

1. **For a bid without rules of its own, the least score beside the gates is 90%.** This replaces the 80% in item 1 of
   ADR-0080. The other conditions of item 3 of ADR-0082 stand: every mandatory gate is closed, no critical requirement
   stands at 0, and no flag on the work of the AI is open. A bid that misses one of them is not ready at any score.
2. **From 80% to its least score a bid is good, and it may not go out yet.** The app says so only when nothing but the
   score holds the bid. An open gate, a critical requirement at 0 or an open flag hides the word, because the bid then
   lacks more than points. This replaces item 4 of ADR-0082. No bid is called "preferred" any more.
3. **The Authority can still set another least score from 70% to 100% for each bid,** with either rule. A tender that needs a
   bid to go out at 85% gets that rule by name and date, and the trace of the rules shows it.
4. **A bid keeps the rules that the Authority saved for it.** Only a bid that has none follows the new default.

### Consequences

- Good: `fr_95_a_bid_is_good_from_80_and_may_go_out_from_90_percent` and
  `fr_95_a_bid_without_rules_of_its_own_asks_for_90_percent_beside_the_gates` hold items 1 and 2.
- Good: the default now agrees with the threshold of 90% that the client proposed.
- Bad: more bids wait at the end. The Readiness screen lists what would raise the score most.
- Bad: a bid that was opened before this change and has no saved rules changes from 80% to 90%. KotevIQ has no published
  release yet, so this concerns test data only. PCs of one team need the same version of the app.

## Considered Options

- **Keep 80% as the release line and only rename the two levels.** Rejected. The app would release a bid that the owner does
  not call ready.
- **Refuse every least score under 90%.** Rejected. A tender can leave no time for the last points, and the Authority answers
  for the bid.
