---
status: accepted
date: 2026-12-30
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# Two people score a released bid without knowing which version they read

## Context and Problem Statement

FR-100 asks for a blind test: does Final Polish make a bid better, and does the score of the Compliance Rail agree with a
person's? The app had a box where the Authority pasted lines of numbers. Nothing made what an evaluator reads, nothing
hid which version was which, and one score replaced another without a trace. The numbers in the box could be anything.

## Considered Options

- The app makes the packs, keeps the order secret, and reads the filled sheet.
- The Authority makes the packs by hand and pastes the numbers, as before.
- A language model scores both versions.

## Decision Outcome

Chosen option: the app makes the packs and reads the sheets.

1. **A pack holds the bid twice**: as the leads published it, and with the texts of Final Polish. Both are plain documents
   that look alike. An inserted text stands behind the paragraph that it belongs to, never inside one, and carries no mark,
   author or source. A section that is a Word or PDF file is the same for both. A section that nobody drafted stands in both
   with its name when Final Polish wrote a text for it. A bid with more than 5,000 lines travels as two plain texts, because
   the worker puts no more in a document.
2. **There are two evaluators, and they read in opposite order.** What somebody reads second is compared with the first, so
   one order would favour one version. A draw at the first pack decides who begins with which. The app does not show it.
3. **The largest difference that people accept is fixed with the first pack of a round.** Nobody can choose it after seeing
   a score of that round. A pack that could not be saved fixes nothing. The audit log names a pack before its file is
   written, so none leaves without an entry.
4. **The sheet asks for 0, 1 or 2 for each requirement**: no answer, a part, the whole answer. The app adds them up with
   the weights and the clauses of the day of the release, so its score and theirs answer the same question.
5. **A sheet counts only when it is finished.** The app names the lines that lack a mark. A corrected sheet replaces the
   one before, and the audit log keeps the fingerprint of each.
6. **Each evaluator stands on a line of their own.** An average hides that two people disagree, and that is the first thing
   to talk about. The line also has the number of clauses that the app scored in full and the evaluator found no answer to.
   The target for it is zero.
7. **There is no test when Final Polish answered no line of the sheet.** Two versions with the same marks would measure
   chance. There is none either for a bid that was sent back, or withdrawn before anybody handed it in. Sheets of an
   earlier round still count for their round.
8. **The packs go with the tender, the scores stay.** A pack knows the clauses. A score is six numbers beside the title,
   and the signed export leaves the title out.

The box was removed. A model as the judge was rejected: it would test one model with another, and the question is what a
person sees.

## Consequences

- Good, because `fr_100_two_evaluators_read_both_versions_in_opposite_order_and_nothing_says_which_is_which` reads both
  packs as an evaluator does.
- Good, because `owasp_csv_no_word_of_a_tender_begins_a_formula` opens the sheet with each separator that an office program
  can be set to. The words of a tender come from outside.
- Bad, because two people for one bid show little. The pilot needs ten tenders before the numbers mean something.
- Bad, because an evaluator may guess from the style which text a model wrote. The version with it is also the longer one,
  and below a section that is a Word or PDF file it stands alone.
- Bad, because a new round lets the Authority choose the accepted difference again, with the scores of the round before in
  view. The table keeps the difference beside each score, so everybody sees that it changed.
- Bad, because whoever saves the packs can open them. The person who gives them out must not say what they saw.
- Bad, because the pack leaves the app without encryption, as the bid pack does.
