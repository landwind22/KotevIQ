---
status: accepted
date: 2026-12-29
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A search warns of a file before its words are used again, and a person lifts the warning

## Context and Problem Statement

A folder of past bids holds more than proof: copies of passports, agreements that forbid disclosure, contracts of earlier
clients, certificates that ran out. The rules that find them existed (FR-13, FR-16), and no screen used them. A search
answered "not expired" for every file. The local model could draft a sentence for one client from the confidential paper
of another. The check that keeps the names of other clients out of a suggestion knew only the buyers of tenders in
KotevIQ (FR-34).

## Considered Options

- Flag the file, keep it out of every reuse, and let a person allow it.
- Flag the file and leave the rest to the reader.
- Leave such files out of the index.

## Decision Outcome

Chosen option: flag, hold back, and let a person decide.

1. **A search says what it found.** A passage shows the flags of its file: identity document, personal details of directors,
   confidential, material of another client. It also shows whether what it states has run out: a day of validity that has
   passed, or a price or a certificate with no recent date. Only the words of the passage count for the dates, because a
   file with ten certificates has ten last days. Of several days in one passage, evidence takes the next one that is still
   to come, so nobody hears too late that a part has run out. A year or a month alone ends with its last day.
2. **A flagged file is held back.** No suggestion is drafted from it, the Bid Manager cannot offer it, and nobody can attach
   it as evidence. The reply to a draft names the files that were held back, so the Authority knows where to look.
   A file can be held back after its words were used, so the same check runs again on what already exists: the Authority
   no longer gets a passage that was offered from it, and cannot accept a suggestion that rests on it. A text that was
   accepted before then stays accepted, and the bid is not released until the Authority takes it back or somebody allows
   the file. A source that was moved, renamed or saved again is found by its content, so it stays the source.
   The PC of the Bid Manager sends the IDs of the offers that it holds back, and no word of them. So the Authority cannot
   release a text that was accepted from one, also when the Bid Manager then takes the offer back, or gets another PC.
   An offer that is taken back stays on the PC of the Bid Manager, out of sight. The Authority can have accepted a text
   from it, and has to know when somebody holds its file back later. The list has room for 900 of them. Beyond that the
   oldest one goes that nobody holds back. When all 900 are held back, the app refuses to take back another, because a bid
   could go out with the words of the one that had to go.
   To hold a file back waits for a release that has begun on the same PC, so no bid goes out from it after the answer. On
   the PC of a Bid Manager the answer comes at once, also without the shared folder. The Authority's PC knows of it once
   both have synced, and until then it can release the text. The names of clients can change at any time, also from another
   PC. So the release looks once more at what its texts rest on, right before it is written.
   The Authority's PC also checks each offered passage against the names that it knows, because the PC of the Bid
   Manager may know fewer, and against its own files, because it can hold the same document under a name that says more.
   It drafts nothing from such a passage and says who can allow it.
   A text that itself names another client is not accepted or released, whatever file was allowed. To allow a file means
   that its words may be read again, and not that the bid may name somebody else.
3. **A person on the PC that holds the file allows it, or holds it back again.** An answer covers the warnings that the
   window showed, and no other. The app notes who, when and which warnings, in one step with the audit entry. The answer
   belongs to the content of the file: a copy needs no second answer, whatever its name is, and a changed file does. A
   flag that the file gets later is asked about again, and so is a client that the shown passage did not name. The answer
   stays on that PC, like the file, and a wipe of the index deletes it.
4. **The flags are those of the whole file**, because an agreement says on its first page that it is confidential. A name of
   another client counts for its passage alone: a list of references names every client, and its other pages are free. A
   name is one client in every spelling. When two spellings are on the list, every passage shows the first of them. French
   writes "d'avis" where nobody means "Davis", so letters behind an apostrophe
   count as a name only when they begin with a capital or the name itself has an apostrophe.
   Evidence is checked by its flags only, because whoever attaches a list of references means to show those names.
5. **The Authority lists the names of other clients.** They stand in the signed file that already carries the names of the
   organisation ([ADR-0071](ADR-0071-the-authority-enters-the-names-of-the-organisation-and-a-file-that-holds-none-of-them-is-no-proof.md)),
   so every PC gets both together. The buyers of the other tenders on a PC count too. The buyer of a tender is not looked
   for in that tender, and neither is a part of its name or its first letters: "NEA" can be the National Energy Authority,
   whichever of the two the tender gives.
   In a tender without a buyer, every client is looked for. A name cannot be in both lists.

A warning alone was rejected, because the model reads no warnings. Leaving such files out of the index was rejected,
because a person who looks for the old agreement has to find it, and because a rule can be wrong.

## Consequences

- Good, because what the model reads has passed the same check as what a person reuses.
- Good, because a wrong flag costs one decision and hides nothing.
- Bad, because the rules know English words, and French ones only in the names of files. A passport scan without text, or a
  contract with no telling name, gets no flag. The model card and the screens do not promise more.
- Bad, because evidence that somebody picks from another folder is checked only when the same content is in the index.
- Bad, because a file that left the index altogether, or an offer that the Bid Manager took back while its file was not
  held back, leaves nothing to check. An accepted text then says that its source is gone, and the bid is released.
- Bad, because a name of a client that is cut between two passages is found in neither. The check of the drafted text
  still finds it there. A copyright notice that is cut right before its owner is read on in the next passage. One that is
  cut inside the name of the organisation is not, so a person has to allow that file.
- Bad, because another client whose name can stand for the buyer, such as one with the same initials, is not looked for
  in that tender.
- Bad, because the notes on a file keep at most 128 KiB of different copyright notices. A file with more of them counts as
  material of another client once the organisation has a name.
- Neutral, because the flags are made when a search first meets a file and kept beside it. A later change of the rules has
  to clear them.

## Confirmation

- `fr_13_a_search_says_what_has_run_out_by_the_dates_that_the_passage_states`.
- `fr_16_a_file_with_a_privacy_flag_is_used_again_only_after_a_person_allowed_it`,
  `fr_16_a_file_that_is_held_back_is_no_evidence` and
  `fr_16_a_file_that_is_held_back_is_drafted_from_only_after_a_person_allowed_it`.
- `fr_16_copies_of_one_file_are_judged_alike_whatever_their_names_are` and
  `fr_16_a_list_of_references_is_evidence_although_it_names_a_client`.
- `fr_16_a_passage_that_was_offered_goes_and_comes_back_with_its_file`,
  `fr_16_the_authoritys_pc_also_holds_back_an_offered_passage_that_names_a_client` and
  `fr_16_a_file_that_is_held_back_without_the_shared_folder_says_that_the_authority_does_not_know`.
- `fr_16_a_bid_is_not_released_with_the_words_of_a_file_that_was_held_back_since`,
  `fr_16_a_bid_is_not_released_with_the_words_of_an_offer_that_was_held_back_since`,
  `fr_16_a_file_that_was_moved_is_still_the_source_that_is_held_back`,
  `fr_16_a_text_that_names_a_client_entered_since_stays_out_of_the_bid_whatever_file_is_allowed` and
  `fr_16_a_release_holds_no_text_that_names_a_client_who_was_entered_meanwhile`.
- `fr_16_an_offered_passage_waits_while_the_authoritys_pc_holds_the_same_document_back` and
  `fr_16_a_draft_without_the_offer_that_names_a_client_says_that_the_bid_manager_decides`.
- `fr_16_a_text_from_the_offer_of_a_pc_that_is_out_of_use_is_still_checked` and
  `fr_16_an_offered_passage_whose_file_left_the_index_goes_back_when_it_names_a_client_entered_since`.
- `fr_16_a_contract_in_a_zip_file_is_material_of_a_client`.
- `fr_16_an_offer_that_is_held_back_later_tells_each_reader_what_they_can_do`,
  `fr_16_a_suggestion_whose_source_is_held_back_since_the_draft_can_only_be_rejected`,
  `fr_16_a_text_that_names_a_client_entered_since_holds_the_release_whatever_was_allowed` and
  `fr_16_a_text_whose_source_is_held_back_since_the_decision_holds_the_release` in the window.
- `fr_16_a_passage_that_names_another_client_is_held_back_and_the_rest_of_its_file_is_not` and
  `fr_16_the_buyer_of_a_tender_is_not_another_client_in_that_tender`, with
  `fr_34_a_part_of_a_name_and_its_first_letters_can_mean_the_whole`.
- `fr_16_a_client_is_one_client_in_every_spelling_and_no_word_with_an_elision` and
  `fr_34_a_client_is_found_behind_an_elision_when_the_text_writes_a_name`.
- `fr_16_a_file_with_more_notices_than_anybody_looked_at_counts_as_one_of_others` and
  `fr_16_a_notice_whose_owner_stands_in_the_next_passage_is_read_to_its_end`.
- `fr_16_an_offer_that_is_taken_back_is_looked_at_once_more`,
  `fr_16_a_list_that_is_full_of_held_offers_refuses_to_take_one_more_back`,
  `fr_16_no_bid_goes_out_after_its_source_was_held_back` and
  `fr_16_two_spellings_of_a_client_on_the_list_are_one_question`.
- `fr_34_a_draft_that_names_an_entered_client_fails_the_confidentiality_check` and
  `fr_34_the_names_of_other_clients_reach_every_pc_and_none_of_them_is_an_own_one`.
