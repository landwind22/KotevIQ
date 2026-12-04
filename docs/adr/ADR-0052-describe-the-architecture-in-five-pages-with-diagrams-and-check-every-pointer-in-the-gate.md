---
status: accepted
date: 2026-12-04
decision-makers: engineering lead (an AI agent). The repository owner asked for the architecture's context, setup, flow and sequence pages to be brought up to date. The owner has not reviewed this record.
---

# Describe the architecture in five pages with diagrams, and check every pointer in the gate

## Context and Problem Statement

The architecture had one explanation page, `docs/architecture/overview.md`, amended in place since
[ADR-0023](ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md). After
ADR-0036 to ADR-0051 it said five things the code no longer does:

- the interface calls five commands, where it calls seven;
- the secret store is DPAPI or the Keychain, with no word of the Secret Service on Linux;
- the Work Pack ID is the creation event's own name, where the name also hashes the ID;
- a PC accepts a first key from the creating PC or the Authority's PC, with no word of the
  commitment that decides whether it keeps the key;
- the isolation hook passes only identifiers and page numbers, where it also passes a directory
  file and a code.

An operation such as replacing a lost Authority PC was described only in a runbook and across
eight records, each of which changes part of the one before. No page showed who calls whom.

The threat model also named two tests that commit 9778011 had renamed or replaced, and nothing
caught it. Each merge checked by hand that the tests it newly cited exist. It did not check the
names already on the page.

How does a reader find how an operation runs today, and what keeps a page from naming code that
is gone?

## Considered Options

- Keep one overview page and amend it at each change.
- Add one page per view, with diagrams as text, and check every pointer in the merge gate.
- Generate the diagrams from the code.
- Build a documentation site with a link checker.

## Decision Outcome

Chosen: one page per view, with Mermaid diagrams in the Markdown, and a pointer check in
`scripts/verify.sh`.

- **Five pages beside the overview.** `context.md` shows the people, the neighbouring systems and
  the parts of one PC, as levels 1 and 2 of the C4 model, and says what each party is trusted for.
  `setup.md` lists the processes, the files in the data folder, the secrets, the layout of a Work
  Pack, the build variants and the CI jobs. `flows.md` follows data across the boundaries, an
  event, a content key, a tender and one round of sync. `sequences.md` shows eleven operations as
  calls between parties, in order. `traceability.md` maps a subject to its records, code and
  tests, draws which record changed which, and lists the limits that are admitted and open. The
  overview keeps the layers and the fold, and its five stale statements are corrected.
- **One mode a page.** The context page explains. The setup and traceability pages are reference.
  The flow and sequence pages describe, and the runbooks stay the only pages that instruct.
- **A trace under each diagram.** Each flow and sequence names its code, its records, the tests
  that hold it and its runbook, so the diagram is where a reader starts for any of the four.
- **Diagrams as Mermaid text.** GitHub renders a `mermaid` block, so a diagram is reviewed as a
  diff, needs no image file and no tool to redraw.
- **Each page says which tree it describes**, by date.
- **A pointer check in the gate.** `scripts/check-doc-pointers.mjs` reads every tracked Markdown
  page and fails on a link to a missing file, a path in code font that does not exist, or a name
  in code font of four or more words joined by underscores that is not a word of any source file.
  Test names have that form. It uses Node's standard library and adds no dependency.
- **Records are not checked.** An accepted record is never edited
  ([ADR-0001](ADR-0001-record-decisions-in-madr-4.md)), the fold contract is a copy of a working
  file whose pointers lead outside the repository, and the changelog is generated.
- **Generated diagrams were not taken.** The steps that matter most happen between people: a code
  read aloud on a call, two share holders typing their shares. No code holds those steps.
- **A documentation site was not taken.** It adds a build and its dependencies for some thirty pages
  that GitHub already renders.
- **Parsing the diagrams in the gate was not taken.** Mermaid's parser needs the `mermaid` package
  and a DOM, 141 packages in all, to catch an error that the rendered page shows a reviewer at
  once.

## Consequences

- Good, because an operation has one diagram that leads to its code, its records, its tests and
  its runbook.
- Good, because a test that is renamed or deleted fails the gate until every page that names it
  follows. The first run found the two stale names in the threat model, and they are corrected.
- Good, because the limits that are admitted and open are listed in one place, each with the
  record that states it.
- Bad, because the check cannot tell whether a sentence or a diagram is true. A changed flow needs
  its diagram changed by hand, in the same pull request. The first draft of the pages passed the
  check with 18 wrong statements in it.
- Bad, because a name of fewer than four words, such as `put_back`, and a symbol such as
  `App::open` are not checked. Shorter names are too often fields and error codes.
- Bad, because the records are not checked, so an old record may name a test that no longer
  exists. The pages carry the current names.
- Bad, because the pages repeat some facts that the security specification, the data model and
  the runbooks own. Each links to the owner.

## Confirmation

- `scripts/check-doc-pointers.test.mjs` holds the check's rules, and the gate's self-test step
  runs it.
- `scripts/verify.sh` runs `node scripts/check-doc-pointers.mjs`, so CI runs it on Ubuntu and on
  Windows.
- On 2026-12-04 Mermaid 11 parsed the twenty diagrams of the five pages with no error. No
  automated check parses them afterwards.
- On 2026-12-04 a second reader, an AI agent that had not written the pages, compared them with
  the code. It found 18 statements that the code contradicts or does not support, and all 18 are
  corrected. The most serious said that everything a PC sends is sealed: the device directory is
  signed and not encrypted, and the security specification now says what the host reads in it.
  The reader opened about 22 of the tests the pages cite. It did not check the Decisions column
  of the traceability table or the runbook links.
