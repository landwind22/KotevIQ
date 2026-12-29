---
status: accepted
date: 2026-12-28
decision-makers: the client, in "Proposed Refinements and Clarifications", items 3 and 4. The details are by the engineering lead (an AI agent), and the client has not reviewed them.
amended-by: ADR-0080, ADR-0082, ADR-0083
---

# A bid is ready at 90% with every mandatory gate closed, and the Authority sets the rule and the list of gates

## Context and Problem Statement

A bid was GO at 99% ([ADR-0006](ADR-0006-readiness-in-whole-numbers.md)). The release asked only for closed gates, so
a bid at 40% could be released. The line was a setting of one PC that no screen could change. Two PCs with different
settings would have shown different verdicts for one bid.

A requirement was a gate only when the words of the tender said that failing it loses the bid. Nobody could see all
gates in one place, or say that the app had missed one.

The client asks for a threshold of 90%. They have not decided between one threshold for everything and a dual one, with
mandatory requirements at 100% and the others at 80% or more. They also ask that the components that make a mandatory
gate are "clearly defined, identified and captured", and will send a list.

## Decision Outcome

1. **A bid is ready when every mandatory gate is closed and its score reaches the rule of the bid.** Both are needed
   to release it. A bid with nothing to score is not ready.
2. **There are two rules, and the Authority chooses.** Under the first, all requirements together reach 90%. Under the
   second, everything but the gates reaches 80%. The first is the default, because it is what the client proposes. The
   least score is a number from 70% to 100%.
3. **The gates stand under both rules.** The dual rule asks for mandatory requirements at 100%, which is what a closed
   gate means. Under the 90% rule, an open gate can still disqualify the bid, so 90% alone is never enough.
4. **The Authority lists the components that the bid cannot do without.** A clause that names one is a gate. A line
   holds a name, then other words for the same thing after semicolons, because tenders say "bid bond", "bid security"
   and "caution de soumission". Lines that share a name become one component with all their names. All words of a
   name must stand in one phrase of the clause, with at most one other word between them. Accents do not matter, and
   neither do English and French plurals, small words such as "of" and "du", or a space before a number, as in
   "ISO9001". A list can be pasted with its numbers and bullets.
5. **The app names every component that no requirement names,** on the Readiness screen and again above the release. It
   knows the requirements that it read from the tender and not every sentence, so a person has to look. It finds
   requirements in English only (G-37), so in a French tender the list finds little. It does not hold the release: the
   list comes from the bid before, and not every tender asks for all of it.
6. **People can overrule the list and the words of the tender, with a reason.** The Bid Manager and the Authority can
   make a requirement a gate. Only the Authority can say that one is not, or change what somebody
   said before (C-10). A gate made by hand stays one when an addendum words its clause anew, also when both happen at
   the same time on two PCs. It follows the new
   sentence that is most like the old one, not the one in the same place. The register on the Readiness screen shows
   each gate, why it is one, who said so and when, whose it is, and whether it is closed.
7. **The rules travel with the tender** as the events `bid_rules_set` and `gate_ruled`. So every PC counts by the same
   rules, and each change keeps its author and time. A released bid keeps the rules it was released under. It still
   takes a gate that a Bid Manager made while the Authority released it. That gate shows as open, and it holds the next
   release when the bid is sent back. Only the PC
   of the Authority can write a release, and it checks the gates and the score first. A sync can bring a lower score in
   while a release runs. So the PC checks again with each event that it writes, on the state that the event is added to,
   and it puts the bid together only after the import, when no lead can change a section any more. Every other PC checks
   the gates again when it takes the release in. It does not check the score again, and it shows the score.
8. **The next bid starts with the rules that the Authority set last on the same PC.** A Bid Manager can open a tender
   and cannot set its rules. Its rules then come when the Authority confirms the deadline. As long as a bid has no rules
   of its own, the form of the Authority starts with the saved ones, so that nobody replaces a long list by one name. An
   Authority with two PCs sets the rules once on each.
9. **INTERMEDIATE still ends at 60%** of the score that the rule asks for. Nobody asked to move that line, and it
   releases nothing.
10. **The desk, the Readiness screen, its history and the forecast lead with the score that the rule asks for.** Under
    the dual rule that is the one without the gates, and its label says so.

### Consequences

- Good: `fr_95_closed_gates_release_a_bid_only_when_its_score_reaches_the_rule_that_the_authority_chose` releases one
  bid under the dual rule that the 90% rule refuses.
- Good: `fr_41_a_listed_component_makes_its_clause_a_gate_on_every_pc_and_what_no_clause_names_is_said` and
  `fr_41_a_gate_by_hand_keeps_who_and_why_and_only_the_authority_takes_one_away` cover the list and the register.
- Good: `fr_41_a_gate_made_by_hand_follows_its_sentence_and_not_its_place_in_the_clause` reorders, renumbers and rewords
  a clause.
- Good: the readiness history now keeps how many gates were open and the score without the gates. Older points say only
  whether the bid was blocked.
- Bad: a clause that names a component in passing becomes a gate too, for example "the bid bond is returned after the
  award". It then counts in the score, and the Authority has to take it away. A gate too many is seen. A missed one
  loses the bid.
- Bad: a bid that could be released below 90% before cannot be released now. The Authority can still set the status of a
  requirement with a reason, or change the rule, and both stay on record.

## Considered Options

- 90% over everything without the gates. Rejected. The client asks for both mandatory gates and a threshold, and one
  missing bid bond among fifty requirements is 98%.
- Only the dual rule. It is what public buyers do: they judge pass/fail criteria first and score only what remains, as
  the [World Bank](https://www.worldbank.org/ext/en/what-we-do/project-procurement/rated-criteria) and the
  [Treasury Board of Canada](https://www.canada.ca/en/treasury-board-secretariat/corporate/organization/professional-audit-support-services/evaluation-criteria.html)
  describe. We recommend it to the client. It is one choice away, and the client has not decided.
- "Mandatory" as every requirement worded with "shall". Rejected. That is nearly every requirement, so the dual rule
  would ask for 100% of the bid.
- A fixed list of components in the app. Rejected. The client will send their own, and it differs by country and work.
