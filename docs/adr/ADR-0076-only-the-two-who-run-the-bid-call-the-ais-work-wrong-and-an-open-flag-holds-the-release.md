---
status: accepted
date: 2026-12-28
decision-makers: the client, in "Proposed Refinements and Clarifications", item 7. The details are by the engineering lead (an AI agent), and the client has not reviewed them.
---

# Only the two who run the bid call the AI's work wrong, and an open flag holds the release

## Context and Problem Statement

The client asks that "the ability to query, challenge or flag AI-generated hallucinations and incorrect
interpretations", about the requirements of the tender and about information from open sources, "should be restricted to
the Bid Manager and Authority Desk".

Before this decision nobody could do it:

- A requirement that the AI had read wrong could be moved or set by hand, and its words stayed wrong. Only an addendum
  could replace them.
- A text that turned out wrong after the release could be sent back by the lead of the section only, for the whole
  release and without a reason.

## Decision Outcome

1. **The Bid Manager and the Authority can flag two things (FR-107).** One is a requirement as it was read from the
   tender. The other is a text that the last release put into the bid. A flag names what is wrong (not in the source,
   wrong words, wrong meaning, weak source) and what the source says. The core refuses a flag from a department lead,
   whatever the interface shows.
2. **An open flag holds the release.** It counts beside the mandatory gates and the score, and both dashboards say so.
   A flag on a clause that an addendum replaces no longer counts. The history refuses a release too while a flag is
   open, so a flag that arrives while the bid pack is made still counts.
3. **The Authority alone finds, because a struck requirement can lose the bid (C-10).** There are three findings, and
   each needs a reason:
   - The AI was right. Nothing changes.
   - The tender says something else. The Authority corrects the words, and says how binding they are: a mandatory gate,
     required, or only recommended. The form asks for the second each time, because a corrected sentence can ask for more
     than the wrong one did. The result is a new requirement, as after an addendum. The lead answers it again, because
     the old answer was to another one. A gate from the list of components, or one that somebody set, stays a gate: the
     list is held against the new words and the ones that they replace.
   - It does not belong in the bid. A requirement leaves the score and stays on record as struck. A text is taken back,
     and its words stay out of the bid for this clause. The core refuses to accept them again, and no release holds them.
4. **Whoever raised a flag can take it back,** with a reason. A settled flag stays in the list and cannot be settled
   again. Another open flag on a requirement that is corrected goes on to the new words, because one finding does not
   answer it. A text that was found wrong cannot be flagged again: the next release goes without it, even when the app
   stopped before the PC of the Authority took it back.
5. **A change to a released bid opens it again,** as a release that an owner sent back does
   ([ADR-0068](ADR-0068-each-owner-answers-a-release-and-one-section-sent-back-opens-the-bid-again.md)). A flag alone
   changes no release.
6. **The lead reads the flag on the own section and has no button for one.** The lead has to know that the words may
   change before answering them.
7. **The page is the source, not what the AI kept of it.** The view of a page shows the text of the page as this PC read
   it from the file. A PC that did not read the file says so. A lead still sees only the own clauses (C-11).
8. **Corrections and struck requirements stand in the trace of changes**
   ([ADR-0075](ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md)).

9. **What others wrote at the same moment is not lost.** The Bid Manager may add an addendum, move the clause or flag it
   on another PC while the Authority corrects it. All three then apply to the corrected requirement. An addendum also
   keeps its other clauses when the Authority struck one that it replaces.

A lead can still ask the tender a question and still tells the Authority about a mistake outside the app. The answer to
a question cannot be flagged: the app keeps no answer, and each one shows the clause that it quotes.

### Consequences

- Good: `fr_107_a_requirement_that_was_read_wrong_holds_the_release_until_the_authority_corrects_it` and
  `fr_107_a_text_that_the_bid_manager_finds_wrong_after_the_release_is_not_in_the_next_one` follow both kinds of flag
  across the PCs of a team.
- Good: `fr_107_what_others_wrote_while_the_authority_corrected_a_clause_is_not_lost` and
  `fr_107_words_that_were_found_wrong_stay_out_although_they_were_accepted_again` cover work on two PCs at once and a
  second acceptance.
- Good: this answers `LLM07:2026` Misinformation and `ASI09` Human-Agent Trust Exploitation with a person who checks the
  source, a second person who decides, and a record of both.
- Bad: one open flag stops a release close to the deadline. The Authority can settle it at any time with a reason.
- Bad: words that were found wrong by mistake cannot come back for the same clause. The Authority asks for another text.
- Bad: nothing checks the corrected words against the page. The app opens the page beside them, and the person who
  corrects answers for the words with name and reason.
- Bad: the flags are not counted as a measure of the AI yet. The evaluation in `eval/` stays the measure.

## Considered Options

- Let the Bid Manager correct and strike too. Rejected. Striking a mandatory gate can lose the bid, and only the
  Authority takes a gate away
  ([ADR-0074](ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md)).
- Let an open flag warn and not hold the release. Rejected. Somebody said that the bid rests on a mistake, and a warning
  is easy to pass.
- Change the words of a requirement in place. Rejected. The evidence and the status of the lead would then stand for
  words that the lead never read.
- Flag a text before the release. Rejected. The Authority decides each text there with its sources in view, and can
  reject it or take the decision back.
