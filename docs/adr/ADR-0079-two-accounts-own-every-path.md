---
status: accepted
date: 2026-12-28
decision-makers: repository owner
---

# Name landwind22 and mpairwe7 as code owners of every path

## Context and Problem Statement

The repository moved to `landwind22/KotevIQ`. `CODEOWNERS` named only `mpairwe7` (ADR-0018), an account that had no
access there, so GitHub reported every line as an unknown owner. Who owns the paths now?

## Considered Options

- Name both accounts on every path.
- Name only the account that owns the new repository.
- Keep `mpairwe7` alone and give that account access.

## Decision Outcome

Chosen option: name both accounts on every path. The repository owner decided it.

- Every line of `CODEOWNERS` names `landwind22` and `mpairwe7`. GitHub takes an approval from either one.
- This record replaces ADR-0018. The rule of the specification stays open: two technical founders review each change to
  crypto, sync, capabilities, licensing and the updater.

## Consequences

- Good, because one owner is valid from the first day, and either can review what the other wrote.
- Bad, because nothing enforces it. GitHub offers branch protection for a private repository only on a paid plan, and
  this one has none. G-18 in `docs/production-gaps.md` stays open.
- Bad, because this file cannot tell whether two people stand behind the two accounts. Two approvals count as two
  reviewers only when they do.

## Confirmation

- `gh api repos/landwind22/KotevIQ/codeowners/errors --jq '.errors|length'` answers 0 once both accounts have write
  access.
