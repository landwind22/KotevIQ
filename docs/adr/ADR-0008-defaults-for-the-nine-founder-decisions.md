---
status: superseded by ADR-0022
date: 2026-11-26
decision-makers: CEO and the two technical founders, as the specification's owner column assigns
---

# Build the specification's recommendation as the default for each of the nine founder decisions

## Context and Problem Statement

Section 7 of the specification lists nine decisions that the founders must take before the
build starts. Signing off that table is the exit test of Phase 0. The code cannot wait for the
sign-off, because several decisions fix types and limits in the domain. What does the code do
until the founders decide?

## Considered Options

- Implement the specification's recommendation for each decision as the default, mark this
  record as proposed, and change the code if a founder decides otherwise.
- Make every decision a runtime setting until the founders decide.
- Stop the build until the table is signed off.

## Decision Outcome

Chosen option: implement each recommendation as the default and leave this record proposed,
because the recommendations are specific enough to build and test, and a changed decision
changes one known place in the code. A runtime setting for each would add options nobody has
asked for.

**This record is not signed off.** Founder sign-off is the specification's Phase 0 exit test.
Until then, every row below is a default, not a decision.

| # | Decision | Default in the code | Owner in the specification | Where it lives |
|---|---|---|---|---|
| 1 | Keys per organisation | Core package 5 keys, Extended package 7 keys | CEO | `Package::key_limit` (`kotev-domain/src/org.rs`), C-01 |
| 2 | Who holds Key 2 | The Bid Manager | CEO | `Role` (`kotev-domain/src/org.rs`) |
| 3 | Encryption scope in the Work Pack | One content key per tender | CTOs | `KeyEpochRotated`, `WrappedKey` (`kotev-domain/src/event.rs`) and ADR-0013 |
| 4 | Phase 2 Work Pack host | The client's shared folder, with immutable files | CTOs | `Transport` (`kotev-app/src/ports.rs`) |
| 5 | Default model and "Mode A as the main experience" | Decided after the three-laptop benchmark. Nothing is decided yet. | CTOs | [`docs/MODEL_CARD.md`](../MODEL_CARD.md) |
| 6 | Mode B provider and region | No provider. Mode B stays off until counsel's opinion for each pilot country. | CEO with counsel | `OrgPolicy::default`, C-13 |
| 7 | Readiness weights and gate | The plan's model plus the mandatory gate (FR-41) | Founders | ADR-0006 |
| 8 | Reminder channels | Email, `.ics` and ntfy push by default. SMS through an office phone with a local SIM, off until switched on. | CEO | `OrgPolicy::default`, `Channel` |
| 9 | Pilot countries | Undecided. Nothing in the code depends on it yet. | CEO | none |

## Consequences

- Good, because the domain's limits and roles have tests now, and the founders review working
  behaviour rather than a table.
- Bad, because the code may build on a decision the founders reverse. Each row names where the
  change would go.
- Bad, because decision 9 fixes the data protection law and the Reference Library scope. Until
  it is taken, the security specification cannot name the law for each country.

## Confirmation

A founder confirms each row by changing this record's `status` to `accepted` in a pull request
that both technical founders approve, or by writing a superseding record for a row they change.
Tests that pin the defaults: `c_01_core_package_stops_at_five_keys`,
`c_01_extended_package_stops_at_seven_keys`, `c_13_mode_b_is_off_by_default`,
`fr_41_blocks_go_when_gate_unmet`.
