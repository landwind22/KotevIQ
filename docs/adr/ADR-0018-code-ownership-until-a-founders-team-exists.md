---
status: superseded by ADR-0079
date: 2026-11-26
decision-makers: repository owner, delegated to the engineering lead
---

# Name the repository owner as code owner until a second reviewer's account is added

## Context and Problem Statement

The specification requires both technical founders to review any change to crypto, sync,
capabilities, licensing and the updater, so no security-critical change has a single reviewer.
`CODEOWNERS` was written with a placeholder team that matches no one, so GitHub treated the file
as invalid and required no code-owner review at all. Only one GitHub account is known for this
repository: its owner. Who owns the security-critical paths today?

## Considered Options

- Name the repository owner on every path now, and add the second founder when their account is
  known.
- Keep the placeholder until a founders' team exists.
- Invent a team name and create it later.

## Decision Outcome

Chosen option: name the repository owner now, because a valid file that requires one real
reviewer is stronger than an invalid file that requires none.

- `CODEOWNERS` names `mpairwe7` on every path, including the security-critical ones.
- Branch protection on `main` should require one approving review from a code owner, the CI
  merge gate, and a linear history.
- The two-reviewer rule from the specification is not met yet. This record says so, and the
  header of `CODEOWNERS` says so.

## Consequences

- Good, because GitHub now enforces a code-owner review on the security-critical paths.
- Bad, because one person can approve a change to the crypto, sync or licensing code. The
  specification's rule needs two.
- Bad, because the owner cannot approve their own pull request, so a change written by the owner
  needs another reviewer with write access or a temporary bypass. Decide which before the first
  outside contribution.
- Revisit when the second technical founder has a GitHub account with access to the repository:
  add them to the security-critical paths, raise the required approvals to two, and write a
  record that supersedes this one.

## Confirmation

- `CODEOWNERS` contains no placeholder. GitHub's "CODEOWNERS errors" view for the repository
  shows none.
- Branch protection is a repository setting that no file can enforce. It has not been set by
  this change.
