---
status: accepted
date: 2026-12-26
decision-makers: repository owner, delegated to the engineering lead
---

# Match a question to its clause by concept and word root, and leave embeddings out

## Context and Problem Statement

A bid manager asks "do we have X?" in their own words and must get the right clause and its status
(FR-97, UC-14). The answer matcher compared lightly stemmed words, so "a down payment" never found
"advance payment". On the synthetic set 29 of the 30 wrong answers were "not found" for a
requirement the tender holds, and the release evaluation failed at 51/81 against a 90% target.

A wrong "met" costs a bid. Whatever finds more clauses must not start to answer questions about
things the tender never asks for. How should a question find its clause?

## Considered Options

- Keep word overlap and loosen its threshold.
- Read questions and clauses as concepts and word roots, with rules that refuse a near match.
- Rank clauses by the cosine similarity of `bge-m3` embeddings
  ([ADR-0057](ADR-0057-adopt-bge-m3-for-local-semantic-search.md)), alone or when the rules find
  nothing.

## Decision Outcome

Chosen option: concepts and word roots. It needs no model, so it works on every PC, and each answer
can be explained by the terms the question and the clause share.

- **Terms.** `crates/kotev-sectionalizer/src/vocabulary.rs` groups the phrases that tenders use for
  one thing ("bid bond", "tender security", "earnest money"). `roots.rs` reduces every other word
  to the root its family shares ("inspect", "inspector", "inspection").
- **Weight.** A term that few clauses hold weighs more than one that many hold. A particular thing
  weighs more than a general word, and a qualifier weighs less than what it qualifies. A clause must
  hold more than half the question's weight.
- **Refusals.** A clause is refused when it lacks a number or an unknown acronym of the question, or
  a particular thing the question names. An ISO 14001 clause never answers a question about ISO
  27001, and a bid bond clause never answers one about a performance bond. Two clauses that fit
  equally well give "not found".
- **Confidence.** High confidence still needs every content word of the question in the clause. An
  answer that rests on a synonym or a word root is low and marked for review. Status still comes
  only from tender state (C-04).
- **Extraction.** "Please provide ...", "We expect you to ..." and "If you ..., list ..." are now
  mandatory requirements. The evaluation notes had left them out on purpose, because they could add
  false requirements. A plainly written tender has no other way to say "must", and a missed
  requirement costs more than an extra one a reviewer rejects. "Please send any questions", "We
  expect the work to ..." and a bare "State your turnover" stay out.

### The vocabulary is general, not fitted

An entry belongs in the vocabulary only when a bid professional would expect it in tenders
generally. The matcher was developed on t01 and t02. t03 was held out until the design was
committed, and then run once. A second check of 53 questions and 26 decoys, over clauses from two
other sectors, was written and committed before the matcher.

### Why embeddings are left out

`bge-m3-q8_0.gguf` (the file ADR-0057 pins, its SHA-256 checked) ranked the clauses for 92 questions
and 102 decoys on 26 December 2026. None came from t03. The right clause came first for 82 of 92
questions, so the model finds clauses well. It cannot tell when no clause answers:

| Least similarity, least lead over the second clause | Right | Wrong clause | Decoys answered |
|---|---|---|---|
| 0.50, 0 | 80/92 | 10 | 68/102 |
| 0.60, 0 | 57/92 | 3 | 10/102 |
| 0.60, 0.06 | 52/92 | 2 | 3/102 |
| 0.70, 0 | 15/92 | 0 | 0/102 |

Used only where the rules find nothing, the third row would answer 6 of the 14 questions the rules
still miss, but at that threshold the model answers 3 decoys that the rules refuse. One of them asks whether ISO 45001 is a
pass/fail criterion, the kind of question a wrong "met" does the most harm to. The threshold would
also rest on one small, synthetic sample.

## Consequences

- Good, because the held-out tender went from 15 to 17 of 26 answers, t01 and t02 from 36 to 54 of
  55, and mandatory recall from 105 to 108 of 108. All 23 decoys stay "not found" and no wrong "met"
  is confident.
- Good, because the matcher refuses more: 57 of 60 further decoys over t01 and t02, against 50 before.
- Bad, because the release evaluation still fails: 71 of 81 answers is 87.7% against 90%. The gap
  between 54/55 and 17/26 shows that the rules fit the tenders they were developed on far better
  than a new one.
- Bad, because more answers cite a wrong clause: three on t03, against one before. All are low
  confidence and marked for review, and one of them reads "met".
- Bad, because t03 is spent. Its misses have been read, so the next change needs a new held-out
  tender.
- Neutral, because the thresholds are not finely set. On t01, t02 and the second check, a coverage
  of 0.55 instead of 0.5 loses no answer and refuses two more of the 60 decoys. A coverage of 0.45
  answers five more of them.
- Revisit when a new held-out tender exists.

One rule was added after the held-out run: what the asker wants to know ("how long", "how much") no
longer breaks a tie between two clauses. It was found by reading t03, whose Q13 cited the tender
security clause as "met" and is now "not found". It changes no count on any tender or check: 17 of 26
on t03 stays 17 of 26. It can only turn an answer into "not found", so it is safe to make without a new
held-out tender.

## Confirmation

- `fr_97_a_question_in_the_askers_own_words_finds_its_clause`,
  `uc_14_a_decoy_in_the_askers_own_words_is_not_found` and
  `t_wrong_met_a_question_matched_to_the_wrong_clause_is_marked_for_review` in
  `crates/kotev-sectionalizer/tests/own_words.rs` hold the second check, with its misses by name.
- `uc_14_a_plausible_question_about_something_the_tender_never_asks_for_is_not_found` in
  `eval/tests/decoys.rs` asks 60 more decoys over the t01 and t02 extractions.
- `t_wrong_met_a_standard_the_question_names_must_be_in_the_clause`,
  `t_wrong_met_a_particular_thing_the_question_names_must_be_in_the_clause`,
  `t_wrong_met_what_the_asker_wants_to_know_does_not_choose_between_two_clauses` and
  `uc_14_two_clauses_that_mean_the_question_equally_well_are_not_found` in
  `crates/kotev-sectionalizer/tests/interrogate.rs` pin the refusals.
- `fr_02_a_plainly_written_tender_binds_the_bidder_without_shall_or_must` and
  `fr_02_courtesy_expectation_and_form_wording_that_ask_nothing_of_the_bid_are_not_requirements` in
  `crates/kotev-sectionalizer/tests/scan.rs` pin the extraction rules and their limits.
- `eval/tests/smoke.rs` runs t01 and t02 in the merge gate.
