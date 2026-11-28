---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# A PC that confirms a retention shred counts retention from its own policy, never less

## Context and Problem Statement

An independent review of [ADR-0034](ADR-0034-attest-take-overs-and-early-deletions-with-the-recovery-key.md)
proved, by running code, that a stolen Authority PC alone could destroy any open tender on every
PC with no share of the recovery kit. The thief records a withdrawal with a retention of zero
days, a close the rules allow before submission, and asks for the retention shred. Every honest
PC counted retention from the close's own `retention_days`, so its software confirmed during its
next sync, with nobody at the keyboard, and every PC purged. That breaks the owner's decision
([ADR-0031](ADR-0031-owner-decisions-recovery-early-deletion-roles-and-names.md), decision 2) that
no tender is lost early without two shares. How long does a confirming PC wait?

## Decision Outcome

A PC confirms a retention shred only when its own clock is past the longer of the close's
`retention_days` and its own organisation policy's `retention_days_after_close` (90 days by
default), counted from when this PC first held the close. The policy is local to each PC, so a
thief who holds the sequencer cannot shorten it on another PC.

## Consequences

- Good, because a stolen Authority PC can no longer shorten retention for other PCs; it still
  needs two shares to delete a tender early.
- Bad, because a client who wants a shorter retention for one tender must use the early-deletion
  ceremony, or every confirming PC's policy must be shorter.
- Bad, because the confirming PC's own policy must not be set below the organisation's agreed
  retention. The policy is set per PC today.

## Confirmation

- `fr_88_a_stolen_authority_pc_alone_cannot_destroy_an_open_tender_with_a_zero_day_close` in
  `apps/desktop/src-tauri/tests/thief.rs`: it failed before the change, with every PC purged.
- `fr_88_a_close_with_a_shorter_retention_than_this_pcs_policy_waits_for_the_policy` in
  `crates/kotev-app/tests/service.rs`.
