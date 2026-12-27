---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# Rare acts name people, and files shared by the team carry a signature

## Context and Problem Statement

A review of the window for daily use, and of the last commands with no screen, found these problems:

- **A hand-over trusted a typed device ID.** The Authority typed 36 characters, and the app checked
  nothing. One wrong character handed the tender to a PC that does not exist, and no PC could take it back
  without the recovery kit.
- **Two files in the shared folder proved nothing.** The status switch (FR-87) had no signature, so
  whoever can write to the folder could turn it. A Proven Set hand-over (FR-96) lay there in the clear,
  with file names and notes.
- **The recovery forms stood open below the daily work**, with no word on when to use them. Every refusal
  read "The ceremony was refused". On a 1366×768 screen the Authority's Operations screen was 9.1 screens
  long and held 92 controls.
- **Long lists had no end.** With 300 requirements, the readiness screen was 40 screens long.
- **Two commands had no screen**: the Authority's own status for a requirement (C-04), and the import of an
  accuracy report.

## Decision Outcome

1. **A hand-over takes the new PC from the signed directory of that PC.** The person chooses the file and
   types the code that the new PC shows. The app refuses a file that another PC signed and a code that does
   not belong to it. A signed directory lists one active Authority PC, the one that signs it, so the new PC
   lists itself first with two recovery shares.
2. **The PC that writes a shared team file signs it.** Other PCs count the status switch only from the
   active Authority PC. The switch carries a counter, and a PC never goes back to a lower one. A Proven Set
   hand-over is also sealed to each active PC of the team, and its ID counts only for the holder who wrote
   it. When someone joins later, the Authority PC seals the earlier hand-overs to their PC too. On each
   alert pass, the Authority PC replaces a shared copy that is missing, changed or older than its own.
3. **A rare act is a closed task that says when to use it.** It names a PC by its person, and accepts a
   device ID only for a PC that the directory does not list. Each refusal says what to do next. An act that
   cannot be taken back asks first, and names what it changes.
4. **A long list shows its first part, the total, and a way to see the rest.** No list starts filtered. The
   filter for open work uses the score and not the status, because a requirement marked Met with expired
   evidence still blocks its gate.
5. **The Authority sets a status on the readiness screen.** The form starts empty, so that no gate closes on
   a value that nobody chose. The reason stays in the audit log.

### Consequences

- Good: `uc_13_an_authority_pc_that_still_works_hands_over_to_the_pc_that_signed_the_new_directory` covers
  the hand-over and its refusals across five PCs.
- Good: `fr_87_a_status_switch_that_the_authority_did_not_sign_changes_nothing` and
  `fr_96_a_handover_is_sealed_in_the_shared_folder_and_a_changed_one_is_refused` cover the two files.
- Good: on the same screen size the Operations screen is 4.9 screens long and holds 49 controls.
- Bad: a planned move of the Authority to a new PC now needs two holders of the recovery kit. It needed them
  before as well, but the runbook said that it did not.
- Good: `fr_87_an_older_status_switch_put_back_changes_nothing_and_the_authority_replaces_it`,
  `fr_96_an_older_handover_put_back_is_replaced_by_the_newest_one` and
  `fr_96_one_holder_cannot_keep_out_the_handover_of_another_by_taking_its_id_first` cover replays.
- Bad: a PC that never read the newest switch or hand-over believes an older signed one until the next alert
  pass of the Authority PC. The worst result is that a lead sees "With authority" where they should see
  "Published", or misses the last notes of a holder who left.
- Bad: the details of an alert, of a layout finding and of a win theme come from the core in English. A
  French window marks them as English.

## Considered Options

- **Keep the typed device ID and check it against this PC's directory.** Rejected: the directory of the old
  PC never lists the new one as an active Authority, so every real hand-over would be refused.
- **Move the recovery tasks to a screen of their own.** Rejected for now: each acts on one tender, and the
  tender's Operations screen is where the runbooks send people.
- **Give every list numbered pages.** Rejected: people search and print these lists, and both work best on
  one page.
