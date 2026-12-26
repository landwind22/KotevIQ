---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# A person chooses who owns each section, and a section moves with its work

## Context and Problem Statement

[ADR-0060](ADR-0060-the-first-authority-starts-the-organisation-in-the-app-and-the-work-pack-folder-is-chosen-in-the-window.md)
left open who owns each section of a new tender. The app chose by itself:

- **It gave sections to department leads in the order of the directory.** The HSE lead could receive
  Finance. Nothing on screen said so, and nobody could change it.
- **It showed one section per person.** With fewer leads than the five sections, one person owned two or
  more, and the window opened only the first. Nobody could answer the requirements of the others.
- **Nothing moved a section.** When a lead left with no successor, their sections stopped.

C-11 lets only the owner of a section publish into it, so a wrong owner blocks real work.

## Decision Outcome

1. **The person who starts a tender chooses the owner of each section**, from the active key holders. The
   form starts with the owners of the newest tender. Where there is none, or its owner has no PC in use,
   it proposes the person who is starting the tender. The app never guesses a lead.
2. **The Authority or the Bid Manager can move a section**, on the Operations screen. A new event,
   `SectionReassigned`, records it. A department lead cannot write that event. Once the Authority has
   imported the draft, only the Authority can move a section, and nobody can after submission. Each
   owner's review accepts a release or sends it back, so a Bid Manager who could take over sections at
   that point could decide every review alone.
3. **A section moves with its work.** Its status, versions, answers and evidence stay. The open missing
   items that the previous owner held in that section move too, so reminders reach the new owner. Items
   they hold in other sections stay with them.
4. **One person can own several sections**, and the Authority and the Bid Manager can own one. The window
   shows one section at a time, with a list to change it. Every command that writes names its section, and
   the core checks that the caller owns it.
5. **A person with no section is told whom to ask**, instead of seeing an error.

### Consequences

- Good: `c_11_a_person_with_two_sections_works_in_each_and_sees_no_third` and
  `fr_03_a_new_tender_starts_with_the_owners_chosen_and_never_guesses_a_lead` in
  `apps/desktop/src-tauri/tests/workpack_functions.rs` cover the path through the app's own functions.
- Good: a section whose owner lost their PC can go on at once, without waiting for a successor's PC.
- Good: `c_10_from_the_import_on_only_the_authority_moves_a_section_so_no_bid_manager_reviews_a_release_alone`
  in `crates/kotev-domain/tests/tender_rules.rs` keeps the reviews of a release with the leads.
- Bad: on the first tender every section starts with the person who creates it, until they choose. The
  form shows this before the tender starts.
- Bad: a build made before this record cannot read the new event. No build has been released, so no
  customer's PC is affected.
- Bad: saving several owners writes one event for each section that changes. If one is refused, the ones
  before it stay. The window says that not all were saved and shows the owners as they are.
- A version the previous owner published while offline, before their PC saw the move, is judged in the
  order the sequencer gives the two events. If the move comes first, the version is refused and reported,
  as any late event is ([ADR-0032](ADR-0032-fold-a-tender-along-the-sequencers-spine.md)).

## Considered Options

- **Give each lead a department in the signed directory.** Rejected for now: it changes a signed format,
  and people cover different departments on different tenders.
- **Hand over the key instead.** That stays the way to replace a person. It moves everything they own on
  every tender, so it cannot move one section.
- **Drop the claims when a section moves**, as a reassigned requirement does. Rejected: that requirement
  goes to another department, which has not checked it. A section stays in its department, and the
  answers belong to the organisation.
