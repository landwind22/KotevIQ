---
status: accepted
date: 2026-12-28
decision-makers: the client, in "Proposed Refinements and Clarifications", item 6. The details are by the engineering lead (an AI agent), and the client has not reviewed them.
---

# Every change after the leads keeps its source, its reason and what the lead had written

## Context and Problem Statement

The client asks that "every insertion or modification made at the Final Authority Gate must be traceable". The system
should name the source of the insertion, the justification for it, and "the relevant input or recommendation from the
lead responsible for that section in previous drafts".

Before this decision, an accepted text kept its source and the time of the decision, and nothing else:

- Nobody was asked why a text went into the bid, and who decided was not kept.
- Taking a decision back wiped it, so the trace had a hole.
- The Authority decided without the draft of the lead on the screen.
- The lead learned how many texts the Authority had added, and not which.
- A status, a waiver or a gate set by hand kept its last reason only. There was no list of them.
- An audit entry that could not be written was dropped without a word (G-34).

## Decision Outcome

1. **A text goes into the bid only with a reason.** The core refuses to accept one without it. A rejection can have a
   reason and needs none, because it changes nothing in the bid.
2. **The Authority sees what the lead wrote before deciding.** The app shows the paragraph of the latest draft that is
   closest to the clause, and the status that the lead gave. An older draft is listed where it said something else.
   The app says so when no paragraph comes close, when the draft is a file that it cannot quote (G-35), or when the
   draft has not arrived. A draft or a status that arrives while the screen is open appears within half a minute.
3. **Each decision is a row of its own that nothing changes.** It holds who decided, when, why, and which draft of the
   lead was the latest one on that PC at that moment. A change by hand holds the same: each event names the events that
   its author had, so the list can tell. A draft or a status that a lead gave earlier and that arrived later is not
   said to have counted. A decision that was taken back stays in the list. So does one on a clause that an addendum
   replaced, also when a late event changes what the store holds of that clause.
4. **The release carries the insertions to the team.** The signed event `ApprovalReleased` names the clause, the text,
   the reason and the latest draft of the lead. The lead reads the insertions of the own section beside the question
   whether to accept the release, and the texts that the release before it held and this one does not. When an addendum
   words a clause anew, the next release goes without the text until the Authority accepts one for the new words. The
   same text, accepted again, counts as kept. A clause can move to another section between two rounds. The lead who had
   the text in the release before is told that it was left out. The screen of another lead shows only how many
   insertions there are (C-11). Their PC holds the event, as it holds every event of the tender.
5. **One list holds every change by hand.** It also shows each status, waiver and gate that somebody set, with the
   value before it, and each clause that moved to another section after its lead had written or the Authority had set
   its status, because the move drops the status. The Authority and the Bid Manager open the list on the Readiness
   screen, and the Authority on the Final Polish screen too. Both can read every draft, so the list quotes the leads to
   both. The newest change stands first. Changes to the rules of
   the bid stand beside the rules, where
   [ADR-0074](ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md) puts them.
6. **The sources stay on the Authority's PC.** The names of files and their passages never travel in an event (C-19). A
   passage that the Bid Manager offers reaches the Authority another way
   ([ADR-0078](ADR-0078-the-bid-manager-can-offer-a-passage-from-the-own-files-and-a-draft-rests-on-it-first.md)). The Bid
   Manager reads the text, the reason and who decided, and is told where the source is. When somebody erases the index
   that the PC made of its files, the names and passages go from the list too, and it says so.
7. **The bid pack holds nothing of this.** A reason can say what the bid lacks, and the client must not read it.
8. **A decision and its audit entry are stored together or not at all.** This closes G-34.
9. **An event that is too large to send is refused before it is written.** Without this, a release with very long
   reasons would stand at the head of the queue, and nothing after it would leave the PC. The texts of a release are
   measured before its round begins, because no lead can write from then on.
10. **A release holds the bid that it was put together from.** When a sync takes in an addendum, a move or a draft in
    between, the app refuses to release, reads the bid again, and the Authority presses once more. It also refuses while
    an accepted text has no reason, as one from an older build can.

### Consequences

- Good: `uc_08_each_insertion_keeps_its_source_its_reason_and_what_the_lead_had_written` follows a text through a
  decision, a change of mind and a second decision.
- Good: `uc_10_the_release_tells_the_lead_and_the_bid_manager_what_went_in_and_why_and_the_client_nothing` reads the bid
  pack and looks for the reason in it.
- Good: `uc_08_a_draft_that_was_not_here_at_the_decision_is_not_said_to_have_counted` and
  `c_10_a_clause_that_moves_keeps_what_its_first_lead_had_claimed_in_the_trace` cover the late draft and the move.
- Good: `c_10_a_change_by_hand_stands_beside_the_draft_and_the_claim_that_its_author_had_here` covers the same for a
  gate that the Bid Manager sets without a network.
- Good: `c_10_a_status_a_gate_and_a_waiver_set_by_hand_stand_in_the_trace_beside_what_the_lead_claimed` covers the
  changes by hand.
- Bad: accepting a text takes one more step. The reason stays when the Authority looks at another suggestion and comes
  back, and the key A goes to the field when it is empty.
- Good: `uc_08_a_text_is_left_out_only_when_no_wording_of_its_clause_holds_it` follows a text through two addenda.
- Bad: "closest" compares words. The paragraph can be about something else, and a person has to judge it. A line that
  looks like one of a table of contents is quoted only where no other part of the draft comes close.
- Bad: the app knows which draft was the latest one, and not whether the Authority read it. The texts of the interface
  say no more than that.
- Bad: beside a change, an older draft shows the status that counts for it today. When a lead works on two PCs at once,
  a status from the second one can appear there although nobody had it at the time. The latest draft is exact.
- Bad: the texts that the Authority rejected or took back stay on that PC, and so does who accepted a text before its
  release. They do not move to a new PC of the Authority (G-38).
- Bad: the Bid Manager learns of a text with the release, and not when the Authority accepts it.
- Bad: the text and the reason of an insertion reach the PC of every lead, because one key seals the events of a tender.
  C-11 decides here what a screen shows, and not what a PC could decrypt.
- Bad: a PC with an older version of the app cannot read a release that names its insertions until it is updated. No
  version was handed out before this one (ADR-0062).
- Neutral: the sample replies that the core records for the interface grew, and with them the share of repeated lines.
  The duplication check leaves these generated files out now, and its limit for all other code goes from 3% to 2.5%.
- Bad: decisions from before this version have no reason and no name, and the list says so. A release from before it
  says only how many insertions it holds, and the lead reads that it does not say where they are.

## Considered Options

- Show the reason only in the audit log. Rejected. The log keeps a hash and no text, so nobody could read a reason.
- Write each decision into the shared Work Pack at once. Rejected. The team would read texts that the Authority had not
  released, and may still take back.
- Ask the lead to approve each insertion before the release. Rejected. The Authority decides (C-10), and the lead can
  already send the whole release back
  ([ADR-0068](ADR-0068-each-owner-answers-a-release-and-one-section-sent-back-opens-the-bid-again.md)).
