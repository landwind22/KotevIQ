---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Make tender state a pure function of its event set

## Context and Problem Statement

Five to seven key holders work on one tender, each on their own PC, often offline. They share
nothing but the Work Pack, which is a log of signed, encrypted events that a shared folder or a hosted
store passes around. There is no server that can read the events and decide who wins a
conflict, because the server holds only ciphertext. Events reach each PC late, twice, or out of
order.

Every PC must still reach the same tender state from the same events, and a PC must never
accept locally what its peers would refuse. How do we hold tender state so that this is true?

## Considered Options

- State is a pure function of the event set. One `apply` function judges both local commands
  and synced events.
- Per-aggregate rows (tender, section, requirement) with optimistic concurrency, where each write
  carries the row version it read, and a stale write is rejected.
- Last-writer-wins rows ordered by wall-clock time.

## Decision Outcome

Chosen option: state as a pure function of the event set, in `kotev_domain::state`, because it
is the only option that converges across PCs that write offline.

- `Fold::of` sorts events by hybrid logical clock, then device ID, then event ID. The order is
  total and the same on every PC.
- A duplicate event ID is ignored.
- An event waits as pending until every event it names in `prev_event_ids` has arrived.
- `TenderState::apply` holds every tender rule. It validates an event completely before it
  changes anything, so a refused event leaves no trace in the state.
- A local command is checked by applying its event to a copy of the state. A synced event goes
  through the same `apply`. An event that breaks a rule is refused on every PC in the same way,
  and the refusal is stored and reported, not hidden.

Optimistic concurrency was rejected because it needs one place that holds the current row
version. Two PCs that write offline both read version 7, both write version 8, and nothing can
reject either. Last-writer-wins was rejected because PC clocks drift and because it silently
drops one author's work, which breaks rule C-08 and the no-overwrite promise.

## Consequences

- Good, because convergence is a property of one pure function, and a property test checks it.
- Good, because read models are projections. `WorkPackService::rebuild` drops and rewrites them
  from the events alone.
- Good, because there is one rule engine. The application layer cannot drift from what peers
  enforce.
- Bad, because folding grows with the event count. A tender has thousands of events, not
  millions, so this is accepted. Snapshots can come later without changing the rule.
- Bad, because an event that a peer accepted under an older build can be refused under a newer
  rule. Events never change meaning, and a new rule needs a new event schema version with an
  upcaster.

## Confirmation

These tests fail if the decision stops holding:

- `the_fold_does_not_depend_on_arrival_order_or_duplicates` and
  `a_refused_event_changes_nothing_and_invariants_always_hold` (property tests in
  `crates/kotev-domain/tests/fold_properties.rs`).
- `two_owners_writing_offline_converge_whichever_arrives_first` and
  `an_event_waits_until_its_parents_arrive` (same file).
- `events_arriving_in_any_order_give_the_same_read_model`,
  `replaying_the_events_rebuilds_the_same_read_models` and
  `a_synced_event_that_breaks_a_rule_is_stored_reported_and_not_applied`
  (`crates/kotev-app/tests/service.rs`).
