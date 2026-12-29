---
status: accepted
date: 2026-11-26
decision-makers: repository owner
amended-by: ADR-0074, ADR-0082
---

# Compute readiness in whole numbers, and keep the mandatory gate separate

## Context and Problem Statement

The Compliance Rail turns a tender's requirements into a weighted percentage and a band: GO at
99% and above, INTERMEDIATE, and NO-GO below 60% (FR-40, FR-95). Every key holder's PC computes
it from the same events, and the Authority acts on the band.

Two problems follow. First, floating-point arithmetic can put exactly 99% on either side of the
line, depending on the order of the additions, so two PCs can show different bands for one
tender. Second, the specification's gap 7 notes that a tender can score 99% while one mandatory
pass/fail document is missing, and that alone can disqualify the bid. How do we compute the
score, and how does a missing mandatory item stop a GO?

## Considered Options

- Integer arithmetic: weight in thousandths times score in half points, bands in basis points.
  A separate mandatory gate (FR-41) that is independent of the percentage.
- Floating-point percentages with an epsilon at each band edge.
- Fold the mandatory items into the weights, with a very large weight for pass/fail items.

## Decision Outcome

Chosen option: integer arithmetic and a separate gate, because it gives the same band on every
PC and a disqualifying gap cannot hide behind a high score.

- A score is 0, 0.5 or 1, held as 0, 1 or 2 half points. A weight is a whole number of
  thousandths above zero (C-05). A tally sums weight times half points, against weight times 2.
- The score in basis points is rounded down. Exactly 9,900 basis points is GO on every PC.
- A section or tender with nothing to score has no score and no band. An empty section is not GO.
- The mandatory gate is open only when every live pass/fail requirement is met with evidence.
  A blocked gate blocks the tender whatever the percentage.
- An organisation can move the band edges, but they must stay in order (FR-95).
  [ADR-0074](ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md) replaced this point and the
  line at 99%. Everything else here stands.
- To approve with a blocking gap, the Authority must name each gap it accepts. Approval fails
  otherwise.

## Consequences

- Good, because the band is a pure function of whole numbers, and the edge case at 99% has a
  test.
- Good, because a missing mandatory document shows as a blocked gate, not as a 99% score.
- Bad, because weights have a resolution of one thousandth. That is finer than any weight a bid
  team sets by hand.

## Confirmation

- `fr_40_a_bid_is_ready_at_exactly_90_percent_and_not_just_under` and
  `fr_40_the_no_go_line_sits_at_60_percent` (`crates/kotev-domain/src/readiness.rs`).
- `a_score_of_nothing_has_no_band` (same file) and
  `a_section_with_nothing_to_score_has_no_band` (`crates/kotev-readiness/tests/rail.rs`).
- `fr_41_blocks_go_when_gate_unmet` (`crates/kotev-readiness/tests/rail.rs`) and
  `fr_41_approve_needs_every_blocking_gap_acknowledged`
  (`crates/kotev-domain/tests/tender_rules.rs`).
- `fr_95_a_threshold_lies_between_70_and_100_percent`.
