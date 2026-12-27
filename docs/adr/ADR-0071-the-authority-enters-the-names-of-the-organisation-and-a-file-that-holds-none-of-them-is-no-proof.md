---
status: accepted
date: 2026-12-27
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The Authority enters the names of the organisation, and a file that holds none of them is no proof

## Context and Problem Statement

Heritage Search labelled every file "Our record", and Final Polish could turn the certificate of a partner
into "We hold" (G-31). The rule that tells own files from others was written and had no caller, because
nothing in KotevIQ knew what the organisation is called (FR-106).

## Decision Outcome

1. **The Authority enters the names on the Organisation screen**: the full name, short forms, subsidiaries.
   The other roles on that screen read them. A name needs two letters and more than a legal ending such as
   "Ltd". There are at most 20.
2. **A file that holds one of the names is the organisation's own.** KotevIQ looks at every passage, every
   heading, and the page headers and footers, because a letterhead is often the only place that names the
   organisation. The worker returns the words of headers and footers apart from the pages, so they never
   become a requirement or a passage. Capitals, accents, punctuation and legal endings make no difference,
   and a name counts only as whole words. One exception keeps French text apart from names: "d'avis" is not
   the name "Davis", unless the name is entered with an apostrophe too.
   A Word file counts the headers and footers that Word shows. It may keep others, such as the one of a first
   page that no longer differs. In a Word file and in a PDF file, each header and each
   footer is read alone, so the end of one and the start of the next never make up a name.
   A ZIP file is several documents, so it is the organisation's own only when each document in it that has
   text holds a name. One without text gives no passage, so nothing of it can be proof. The path of a
   document inside the ZIP file does not count.
   A ZIP file that gives two documents the same path is not read, because they could not be told apart.
3. **There are three answers: ours, not ours, and not known.** Until someone enters a name, and for a file
   that changed or left the index, nobody can tell. The screens then say so and claim nothing. A file that
   is read again with the same path and bytes stays the same file.
4. **The label is worked out at each search** and is not stored. A changed name counts at once, without
   reading the files again. The column `ours` of the index was never written and is gone. Because the index
   did not keep headers and footers before, migration 22 makes the next run read every file once more.
5. **The names travel as one file in the shared folder**, `organisation-names.json`. The Authority's PC signs
   it and seals it to each active PC, as for the other files of the team
   ([ADR-0064](ADR-0064-rare-acts-name-people-and-files-shared-by-the-team-carry-a-signature.md)). Each change
   has a higher number, so an older file that someone puts back changes nothing. The number is the time in
   seconds, because a PC that was restored from a backup does not know which numbers the others have seen.
   When its clock is behind too, its number may not be higher. Names that have yet to reach the folder
   therefore take the number after the one in the folder. The Authority's PC writes
   the file again when it is gone, or when a PC joined later. Each PC takes the names into its own store in
   the pass that it makes every minute, so a search never waits for the folder. Names saved while the folder
   is out of reach hold on the Authority's PC at once and reach the others with a later pass.
6. **Heritage Search lists the own files first.** The others stay in the list with their label. A search
   lists 20 passages. When fewer than three of them are own ones, KotevIQ looks through the best 1,000 for
   more, so that one thick manual of a partner cannot hide the organisation's own proof. Final Polish
   searches in the same way.
7. **Final Polish never gives the model a file of others.** The Authority reads which files were left out,
   because an own file that does not name the organisation may be among them. It reads this after each draft,
   also after one that gave a suggestion.
8. **A suggestion that rests on a file of others cannot be accepted.** This covers those drafted before the
   names were known. The same holds when its file was changed or removed since the draft: nobody can tell
   whose document it was, and removing the partner's file must not make its text acceptable, also when no name
   is entered. The Authority can only reject it. One that was already accepted stays so and shows the label,
   because it is a decision of the Authority. The answer follows the names of the moment. When the Authority
   takes all names back, a file that is still in the index is of unknown origin again, and a suggestion that
   rests on it can be accepted as before the first name. The same person enters the names and accepts
   suggestions, and the audit log records each change of the names.

### Consequences

- Good: `fr_106_a_file_that_does_not_name_the_organisation_is_no_proof` and
  `fr_106_a_search_says_whose_document_each_file_is_and_lists_the_own_ones_first` run from an indexed file to
  what the screens show.
- Good: a search in 20,000 pages of files that never name the organisation took at most 0.35 seconds on one
  laptop with an unoptimised build. Without names it took 0.08 seconds.
- Bad: a document that names the organisation and a partner counts as own. A certificate of a partner in a
  joint venture is an example. The screen still asks the Authority to check whom the passage is about.
- Bad: a short form that is also a common word or a place makes files of others count as own. The hint beside
  the field warns of this.
- Bad: an own file that never names the organisation is labelled "Not ours", such as a method statement
  without a letterhead. The Authority can add a name that the file does hold, and nothing else.
- Bad: a ZIP file with one document of others, or with an own one that bears the name only in its page header,
  is labelled "Not ours" as a whole. Unpacked, its documents are judged one by one.
- Bad: a name is found across a line break, because title pages and letterheads often break it. So the last word
  of one paragraph and the first of the next can make up a name when they stand on one page.
- Bad: a name that stands only in a logo is not read, and a scan whose text was read wrongly can miss it.
- Bad: names in a script without spaces between words, such as Chinese, are found only where they stand
  alone.
- Bad: when a new Authority PC takes over, after a loss or as planned, its Authority enters the names again.
  It never held the old ones, because each PC takes names only from its present Authority. While an old PC
  still runs after a planned change, it writes its own names back, so it is retired first. The other PCs
  keep the last ones until then, and those include names that a thief signed with the lost PC before the
  take-over.
- Bad: with a hosted Work Pack, this file stays on the PC that wrote it, like every other signed file of the
  team. The other PCs then show "Owner not known".
