---
status: accepted
date: 2026-12-28
decision-makers: delegated
---

# Read chosen tender files one by one, and give the window only a number and a name for each

## Context and Problem Statement

A tender arrives as several volumes, and its addenda follow over weeks. The Operations screen took one
file at a time (FR-01, FR-06). It also had three faults:

- The browser version opened no file selection. It reported a file that nobody had chosen.
- An addendum chosen before the main document was saved as a main document, without a word.
- A file with a password answered `denied`. The interface reads that code as "KotevIQ is locked", so the
  user landed on the start page and learned nothing about the file.

How does the app take several files, so that the user sees progress and an answer for each one, while
the paths stay in Rust (C-19)?

## Considered Options

- One command opens the dialog. The core keeps the paths and answers a number and a name for each file.
  The window then asks for each file by its number.
- One command opens the dialog, reads every file, and answers when the last one is done.
- The window receives the paths and sends them back.

## Decision Outcome

Chosen option: one command for the choice and one for each file. A long PDF takes minutes, so an answer
that waits for the last of five files leaves the user without news for too long. The third option breaks
C-19.

- `choose_tender_files` opens the dialog. `ingest_tender_file` reads one file by its number, once. A
  second try needs a new choice.
- The window reads the files in the order of their names, and "Addendum 2" stands before "Addendum 10". A
  later addendum can replace a clause of an earlier one, so the order counts.
- Each file is a command of its own. A locked app therefore reads no further file (FR-74), and one bad
  file does not stop the others.
- Reading a file does not count as activity of the person (ADR-0068). A long batch cannot hold the app open
  after the user has left. An app that locks while the dialog is open answers no name and keeps no path.
- One choice is at work at a time, from the open dialog to its last file. The lock ends it, and the core
  forgets its other files. After the last file the screens refresh once, which counts as activity like any
  other refresh. The app therefore locks at most one idle limit after the batch ends.
- The core finds the requirements first, and then stores the document, its page texts and its requirements in
  one transaction. An app that locks or closes meanwhile leaves no document without its requirements, and
  neither does a colleague whose change arrives meanwhile. The user can choose the file again. Just before it
  stores them, the core checks the lock again, and it compares an addendum with the clauses that count at that
  moment.
- `denied` says that the app is locked, not that the file was refused. A file can be stored in the moment before
  the lock. The list of the tender's documents shows it after the unlock.
- An addendum names the main document that it changes, and the core checks that this document exists. The
  screen offers the choice only when it does.
- The core answers `file_not_opened`, `file_type_not_read` and `already_added` for a file. It never answers
  `denied`.
- The browser version opens the browser's own file selection. It reads text and Markdown files in the page,
  and says that it cannot read the other types.

## Consequences

- Good, because the user sees which file is being read, and what became of each one, also after a visit to
  another screen.
- Good, because a file that the tender already holds is refused at once, not after minutes of reading.
- Bad, because the progress is lost when the window closes or the app locks. The files that were read stay in
  the tender. Choosing the same files again adds the missing ones, and says for the others that they were
  already added.

## Confirmation

- `fr_01_the_window_reads_each_chosen_file_once_by_its_number_and_never_learns_a_path`
  (`apps/desktop/src-tauri/src/shell.rs`).
- `fr_01_the_same_file_is_added_once_and_the_refusal_says_so`,
  `fr_06_an_addendum_needs_the_main_document_that_it_changes` and
  `fr_01_a_file_that_does_not_open_is_not_reported_as_a_locked_app`
  (`apps/desktop/src-tauri/tests/intake.rs`).
- `fr_74_a_file_whose_reading_outlives_the_lock_is_not_added_by_halves` and
  `fr_06_an_addendum_is_compared_with_what_a_colleague_changed_meanwhile` (same file).
- `fr_06_a_document_and_its_requirements_are_stored_together_or_not_at_all` (`crates/kotev-app/tests/service.rs`).
- `fr_74_reading_several_files_does_not_hold_the_passcode_lock_open` (`apps/desktop/src/app/idle.test.tsx`).
- The tests in `apps/desktop/src/features/operations/tender-files.test.tsx`.
