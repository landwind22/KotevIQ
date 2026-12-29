---
status: accepted
date: 2026-12-29
decision-makers: AI agent, for the repository owner to review
---

# The index holds only what the allowed files show now

## Context and Problem Statement

Heritage Search reads the folders that a key holder chooses and keeps their text in the encrypted store. The text could
outlive the reason to hold it, in five ways:

- A folder could not leave the list. Marking it "left out" kept what had been read before (G-21).
- A file that was replaced by one that is damaged, too large or empty kept its old passages (G-33). So did a file that
  was replaced by one with a password.
- On Linux, a deleted file stayed until the next full run.
- When two rules covered one file, its row named one of them. After that rule had gone, nothing removed the file.
- SQLite's word index only marks a deleted word. The word stayed in the store after a removal, and also after "Wipe this
  PC's search index", although `secure_delete` is on.

Final Polish drafts from these passages, so an old one could reach a bid. When does text leave the index, and what is
left of it?

## Considered Options

- Compare the index with the folder rules after each change of a rule, and at the start of each run.
- Remove a folder's files by the ID of the folder.
- For the words: turn on the `secure-delete` option of FTS5, write the word index anew after each removal, or merge it in
  steps.

## Decision Outcome

Chosen option: compare with the rules, and merge the word index in steps.

- A rule decides, not a folder ID. After a rule is saved or taken off the list, every file that no rule allows leaves
  the index. Each run starts with the same comparison, so it finishes a removal that a crash cut short. A run follows a
  change of the list: it looks at the rules before each write, for a whole run and for one changed file, and compares once
  more at its end. One lock covers the look and the write, and the comparison after a change of the list, so neither can
  undo the other. Nothing is parsed while it is held.
- A removal acts only on the rule that the person saw. If the rule changed in the meantime, it stays.
- A file that is gone from the disk leaves when every folder on the list that holds it was read whole and none showed it.
  A folder that is there but cannot be reached was not read whole.
  Folders are compared without their capitals, as Windows does.
- A folder that was left out can be read once it is off the list. The app asks for that in a dialog of the operating
  system, which the web view can neither draw nor answer, as it does for every folder that is added (C-19).
- A file leaves when the parser refuses it, finds no text in it, or when it has grown past the size limit. When the
  worker stopped, cannot open the file or has no parser for it, nobody can tell. The text then stays for two tries, and the third
  failure of the same version takes it out. A removal that fails, because the app was locked in that moment, is tried
  again with the next run.
- A locked file keeps its name in the list of locked files, and no text.
- `Store::tidy_word_index` merges the word index at the end of each run and after each change of a rule. A wipe writes it
  anew and cuts the write-ahead log.
- What a suggestion took from a file stays with the suggestion, and what somebody offered stays with the offer (ADR-0075,
  ADR-0078). They belong to the record of the tender, and the suggested text holds the same words. They go with the
  tender, and those of suggestions also with a wipe. The dialog says so before a folder leaves the list.

The `secure-delete` option was measured and left out. On 40,000 passages, on one Linux PC, in a debug build:

| Way | Removing 250 files (10,000 passages) | Longest single write |
|---|---|---|
| `secure-delete` option | 77 s | 77 s |
| Mark, 25 files a write, then merge in steps | 3.1 s + 1.3 s | 0.3 s |

## Consequences

- Good, because a search and a draft show nothing that the files on the list do not show now.
- Good, because the words of a removed file leave the store, and the vectors did already: `sqlite-vec` 0.1.9 zeroes them.
- Bad, because the words of a file that was deleted on disk stay in the encrypted store until the next run ends.
- Bad, because a folder that is put back on the list has to be read again.
- Bad, because deleted text can stay in free blocks of the disk, and in backups. The store is encrypted, and only the
  destruction of its key ends that. NIST SP 800-88 Rev. 2 names it cryptographic erase.

## Confirmation

- `a_file_that_leaves_the_index_leaves_no_word_and_no_vector_of_it_behind` reads the pages of the word index.
- `fr_11_a_file_that_can_no_longer_be_read_leaves_the_index_and_one_that_the_worker_missed_stays`.
- `apps/desktop/src-tauri/tests/index_forgets.rs` takes a folder off the list, cuts a removal short, deletes a file, changes a rule while
  the person is asked, closes a folder for a while, and locks the app during a read.
- `apps/desktop/src-tauri/src/indexer.rs` changes the list during a run, puts a searched folder in one that is left out,
  changes the capitals of a folder, moves a folder away, and holds a file that the worker cannot open.
