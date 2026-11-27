---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Record architecture decisions as MADR 4.0 files

## Context and Problem Statement

KotevIQ makes promises to clients that depend on design choices: what leaves the PC, who holds
the keys, how a "met" answer is reached. Two technical founders change the code, and client IT
auditors read the reasoning. The specification asks for each decision to be an ADR in MADR
format, with accepted records never edited (section 9, "Auditability and supply chain"). How do
we record decisions so that a reader can see what was decided, why, and whether it still holds?

## Considered Options

- MADR 4.0.0 files in `docs/adr/`, one decision per file, never edited once accepted.
- Free-form design notes in the wiki or the pull request description.
- Michael Nygard's original ADR template.

## Decision Outcome

Chosen option: MADR 4.0.0 files in `docs/adr/`, because the specification names MADR, the files
travel with the code they describe, and MADR's "Confirmation" section names the check that keeps
each decision true.

The rules for this repository:

- A record is a file `docs/adr/ADR-NNNN-<short-title>.md`. Numbers are never reused.
- Each record has YAML front matter with `status`, `date` and `decision-makers`, and these
  sections: Context and Problem Statement, Considered Options, Decision Outcome, Consequences
  and Confirmation.
- `status` is one of `proposed`, `accepted`, `rejected`, `deprecated` or
  `superseded by ADR-NNNN`.
- Once a record is accepted, nobody edits its text. A later record supersedes it, and the only
  change to the old file is its `status` line.
- Every record is listed in [`docs/adr/README.md`](README.md) in the same pull request.
- Lowering a quality-gate threshold, widening the licence allow-list, or adding a dependency
  needs a record or a note in an existing one.

## Consequences

- Good, because a reviewer reads one file to learn why the code has its shape.
- Good, because the Confirmation section points at a test or a gate, so a decision that stops
  being true fails a check rather than going stale.
- Bad, because a superseded record stays in the folder. The index marks its status so readers
  are not misled.

## Confirmation

Reviewers check new records against this list in the pull request. The index in
[`docs/adr/README.md`](README.md) must list every file in `docs/adr/`. No automated check
exists for this yet.

## More Information

MADR 4.0.0 is the current release of the template as of 2026-11-26
([ADR-0012](ADR-0012-standards-baseline-november-2026.md)). The repository owner's standing rule
also asks for these sections.
