---
status: accepted
date: 2026-12-29
decision-makers: repository owner
amended-by: ADR-0083
---

# The gates at 100% and the rest at 80% is the rule of a new bid

## Context and Problem Statement

The client proposed a threshold of 90% and left open whether to use a dual one: mandatory requirements at 100%, and the
others at 80% or more. [ADR-0074](ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md) built both
rules, made the 90% the default, and recommended the dual one. The repository owner has now chosen the dual rule.

## Decision Outcome

1. **A bid without rules of its own is ready when every mandatory gate is closed and everything else scores at least
   80%.** This replaces the default in item 2 of ADR-0074. The rest of that record stands.
2. **The Authority can still choose 90% over everything,** or another least score from 70% to 100%, for each bid. The form
   shows the dual rule first.
3. **A bid keeps the rules that the Authority saved for it.** Only a bid that has none follows the new default.
4. **The forecast names no date when only gates are missing.** The score then has nothing left to climb, and the app said
   "Estimated days to GO: 0" for a bid that it refused to release. It now says that the open gates hold the bid.

### Consequences

- Good: `fr_95_a_bid_without_rules_of_its_own_asks_for_80_percent_beside_the_gates` holds the default, and
  `the_forecast_names_no_day_when_only_open_gates_hold_the_bid` holds item 4.
- Good: public buyers judge in the same way. They check pass/fail criteria first and score only what remains.
- Bad: a bid can go out with a fifth of its other requirements unmet. The Readiness screen lists each of them.
- Bad: a bid that was opened before this change and has no saved rules changes from 90% to the dual rule. KotevIQ has no
  published release yet, so this concerns test data only. PCs of one team need the same version of the app.

## Considered Options

- Keep 90% over everything. Rejected by the owner. It hides an open gate among many closed requirements, and it counts
  the gates twice, once as gates and once in the score.
- Take the choice away. Rejected. A tender can ask for more, and the Authority answers for the bid.
