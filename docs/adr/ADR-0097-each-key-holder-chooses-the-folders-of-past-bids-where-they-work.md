---
status: accepted
date: 2026-12-30
decision-makers: AI agent, for the repository owner to review
---

# Each key holder chooses the folders of past bids where they work

## Context and Problem Statement

A search in past bids covers only the folders that the person chose on their own PC (FR-10, UC-03). Any key holder may
choose them, and the core let every one of them do so. The window had the list of folders only on **Operations**, which a
Department Lead cannot open. So a lead could search from **My section** and never found anything, and the screen said that
nothing matched. No test failed, because the tests of the core save a folder directly, and the sample data has one.

Where does a lead choose the folders?

## Considered Options

- Open **Operations** to leads. It shows the outcomes of other tenders, the keys and the deadline, which a lead has no
  part in.
- Let the Authority choose the folders for every PC. The Authority would have to know the paths on each PC, and FR-10
  gives the choice to the person whose files they are.
- Show the same panel on **My section**.

## Decision Outcome

Chosen option: the same panel, on **My section** for a Department Lead and on **Operations** for the others.

1. The command `heritage_folders` lists the folders of this PC for every key holder, by name and without the path. The
   overview of Operations no longer carries them, so there is one place that says which folders are searched.
2. When a search finds nothing because no folder is chosen, the screen says so, and names the panel.

## Consequences

- Good, because a lead can bring in proof from their own files, which the readiness of a section rests on.
- Bad, because a Bid Manager or an Authority who owns a section has to go to **Operations** for the folders.

### Confirmation

`fr_84_a_lead_search_finds_only_files_indexed_on_their_own_pc` in Rust, and
`uc_03_a_lead_chooses_the_folders_of_past_bids_and_then_finds_passages` and
`uc_03_folders_that_could_not_be_read_are_not_shown_as_no_folders` in the window. The replies `heritage_folders` and
`operations_overview` are fixtures of the contract test.
