---
status: accepted
date: 2026-11-27
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# Say who made each recorded decision, and mark the records the owner has not reviewed

## Context and Problem Statement

Records ADR-0001 to ADR-0026 name the repository owner as decision-maker, some with "delegated
to the engineering lead". An independent review of the bootstrap's decision trail found that
these labels read as the owner's approval where the owner gave none. The owner gave three
instructions during the bootstrap: build the system from the specification, decide three named
open questions and record them, and adopt the specification's defaults for the nine founder
decisions. An AI agent acting as engineering lead made every other choice. Accepted records are
never edited ([ADR-0001](ADR-0001-record-decisions-in-madr-4.md)), so the labels cannot be
corrected in place. How does a reader learn who decided what?

## Considered Options

- Record the true decision-maker of each earlier record here and in the index, and label new
  records truthfully.
- Edit the front matter of the earlier records.
- Leave the labels and rely on the commit history.

## Decision Outcome

Chosen option: record it here and in the index, because it keeps the rule that accepted records
are not edited and puts the answer where a reader starts.

The index in [README.md](README.md) has a "Decided by" column with one of three values:

- **owner**: the repository owner gave the instruction. Only
  [ADR-0022](ADR-0022-adopt-the-defaults-for-the-nine-founder-decisions.md) is in this group. The
  specification assigns four of its nine decisions to both technical founders or to the CEO with
  counsel, and only one person instructed it.
- **delegated**: the owner asked the engineering lead to decide the question, and the lead chose
  the answer. ADR-0015 and ADR-0016 (how the Authority's key reaches a PC), ADR-0017 (the SLSA
  level) and ADR-0018 (code owners).
- **lead, not reviewed**: the engineering lead decided while building, under the general
  instruction to follow the specification. The owner has not read the record. Every other
  record is in this group, including this one.

In the second and third groups, "accepted" means the decision is in force in the code. It does
not mean the owner approved it.

A new record names its true decision-maker in its front matter. The owner moves a record to
"owner" with a commit that changes only that record's row in the index.

The records in the third group that carry security, legal or cost weight, to review first:

- [ADR-0009](ADR-0009-specification-inconsistencies.md): how places where the specification
  disagrees with itself were read, including the 90-day default before a closed tender is
  destroyed.
- [ADR-0010](ADR-0010-supply-chain-and-release-signing.md) and
  [ADR-0026](ADR-0026-ci-on-github-hosted-runners-for-now.md): release signing, and CI on
  GitHub-hosted runners where the specification says self-hosted.
- [ADR-0013](ADR-0013-key-hierarchy-and-key-delivery.md),
  [ADR-0020](ADR-0020-protect-local-secrets-with-the-os-data-protection-apis.md) and
  [ADR-0024](ADR-0024-harden-the-event-fold-against-a-modified-client.md): keys, local secrets
  and the rules that decide which signed events count.
- [ADR-0021](ADR-0021-licence-exceptions-accepted.md) and the statements in
  `docs/security/vex/`: licences and advisories accepted without the two founders.
- [ADR-0025](ADR-0025-rules-decided-while-fixing-the-second-review.md): the reminder, extraction
  and Final Polish rules, with three questions it leaves for the owner.

## Consequences

- Good, because nobody reads an agent's choice as a founder's approval.
- Bad, because the front matter of 25 records still says "repository owner". A reader who opens
  a record without the index sees the old label.
- Bad, because 21 records wait for one person to review them.

## Confirmation

- The "Decided by" column in [README.md](README.md) lists every record.
- No automated check ties the column to the front matter. A reviewer checks a new record's
  front matter against its row.
