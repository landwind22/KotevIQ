---
status: accepted
date: 2026-12-27
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# Final Polish drafts one suggestion at a time, from the Authority's own files

## Context and Problem Statement

Final Polish was always empty in a real build (G-02). The core could draft a text and check it, and nothing
asked it to. The sample data hid that. The settings would not have worked either:

- The largest request held 9,009 tokens, and the local server was started with room for 2,048. It refused
  the request.
- The app waited 60 seconds. Usual requests took 21 to 67 seconds on a laptop without a GPU.
- When the files did not answer a requirement, the model made up an answer. It had no way to say so.

## Decision Outcome

1. **The Authority asks, for one requirement at a time** (C-10). The model writes for up to some minutes, so
   nothing starts by itself. The rest of the app stays usable meanwhile, and extraction waits its turn at the
   model instead of using up its own time limit there.
2. **The sources are the best three passages of the files that this PC indexed for the Authority.** Every
   document of a tender that KotevIQ knows is left out. A tender says what a bidder must hold, which proves
   nothing about this bidder.
3. **"No answer" is an answer.** The model first says whether the passages answer the requirement, and writes
   only then. The Authority reads that the files do not answer, or what a discarded text got wrong. A text
   that fails a check is never shown or saved (C-09).
4. **The request fits the server.** The requirement and each passage are cut to a fixed length, the server
   gets room for 4,096 tokens, and a draft may take six minutes. A test holds the largest request to that
   room.
5. **A passage is as old as the dates it states.** The index knows no document date, so every price, number
   of people and certificate would have counted as out of date. The newest date in the passage that is not in
   the future now counts, and the Authority sees it. A certificate that states its last day is held to that
   day (FR-92). A passage that states a past last day, or one that cannot be read, proves nothing, whatever
   the text says. The date of the file does not count: an old certificate downloaded today is still old.
6. **The Authority reads the passage itself**, with the name of the file and the page. Before, the screen
   showed the ID of a file.
7. **A decision can be taken back until the release.** After it, no suggestion can be asked for, decided on or
   taken back, because the bid pack is made. Before, one accepted after the release counted as released
   although the bid did not hold it. A decision made in the other window while the release runs waits for
   it, and is then refused.
8. **One requirement gets one text.** While a suggestion is accepted, or passed its checks and waits, the
   requirement gets no second one. A text for a clause that an addendum replaced or withdrew stays out of the
   bid, and the screen says so.
9. **A reply that outlives the lock stays in the core** (FR-74). The app can lock while the model writes. This
   now holds for every command of the window.
10. **A wipe of the index takes the passages too.** A suggestion keeps the text it was checked against, and a
    departing key holder wipes the index so that no words of the files stay. A draft that is running during
    the wipe is not kept.
11. **A draft that is ready does not open by itself** (C-10). The Authority may be reading another suggestion,
    and one key accepts the one on show.

### Consequences

- Good: `uc_08_the_authority_gets_a_suggestion_from_an_own_file_takes_a_decision_back_and_releases_the_text`
  runs from an indexed file to the released document, with a scripted model.
- Good: with the pinned model and the server settings of the app, a draft from one passage took 24 to 58
  seconds on that laptop. Five in a row were right and passed the four checks. Before, three in five were
  refused because the model wrote "with validity until" for "valid until".
  `the_real_model_drafts_from_an_own_file_when_one_is_named` repeats one by hand.
- Good: asking first whether the passages answer helped. In one round of seven requirements, three that the
  passages answer and four that they do not, the model was right on all seven. Two wordings that only allowed
  an empty text were each right on six. Seven requirements are a trial and no measure of quality.
- Bad: it needs the local AI, which no installer holds yet (G-09).
- Bad: the checks prove that each statement stands in a source, not that it answers the requirement. Asked for
  a certificate that the files do not hold, one of the other wordings named two that they do. The Authority
  has to compare the text with what the tender asks.
- Bad: the confidentiality check knows email addresses and the buyers of the other tenders on this PC. It
  cannot know a client that never had a tender here. Since
  [ADR-0092](ADR-0092-a-search-warns-of-a-file-before-its-words-are-used-again-and-a-person-lifts-the-warning.md)
  the Authority can list such clients, and the check knows those too.
- Bad: the rules for dates read English words such as "valid until" and "expiry". They refuse a text when in
  doubt, so a good certificate can be refused too, and an unusual wording can still hide a last day.
- Bad: a tender that this PC cannot open is skipped, so its buyer is not looked for and its documents can be
  cited.
- Bad: KotevIQ does not know whose document a file is. A certificate of a partner in a searched folder can
  become "We hold". The screen asks the Authority to check that.
  [ADR-0071](ADR-0071-the-authority-enters-the-names-of-the-organisation-and-a-file-that-holds-none-of-them-is-no-proof.md)
  changes this once the Authority entered the names of the organisation.
- Bad: the consistency check reads text drafts only. The screen names the sections whose draft is a file.
- Bad: an old tender document in a searched folder can still be cited when KotevIQ does not know that tender.
- Bad: a reason for "no suggestion" is shown once and not stored.
- Bad: a draft is lost when the app locks before it is ready. The store is closed by then.
- Bad: the pinned model uses about 8.5 GiB of memory while it writes, so a PC with 16 GB is slow meanwhile.
