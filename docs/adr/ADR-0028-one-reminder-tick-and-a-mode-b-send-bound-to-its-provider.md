---
status: accepted
date: 2026-11-27
decision-makers: engineering lead (an AI agent). The repository owner has not reviewed this record.
---

# Plan and send reminders in one tick, and bind a Mode B send to its provider, its minute and its log row

## Context and Problem Statement

An independent review of the fixes in
[ADR-0025](ADR-0025-rules-decided-while-fixing-the-second-review.md) proved eight defects by
running them. Four are in the reminder engine. A deadline moved to later the same day got no
reminder at all, because a stored reminder did not say which deadline it was planned for, so
rows of the old deadline outranked the catch-up rows of the new one. Planning and sending were
two functions that undid each other, and one call with a wrong clock expired every pending
reminder. Four are in Mode B. A permit bound one of the three text fields of a request, named
its provider by label only, never expired, and returned a log row the caller could drop. The
quote check, the notify address rule and the permit's protection against copying held under
the same attack. Which rules replace the ones that failed?

## Considered Options

- Put the missing fact into the data: a slot carries its deadline, a provider record carries its
  address, and one entry point does the work that two could do out of step.
- Add a special case for each failing input.
- Check more at run time and leave the types as they were.

## Decision Outcome

Chosen option: put the missing fact into the data, because each defect came from a comparison or
a call the types allowed and should not have.

Reminders (`kotev-deadline`, `kotev-domain::notification`). These replace the reminder rules of
ADR-0025 where they differ:

- A slot carries `deadline_at`, the deadline it was planned for, and the dedupe key includes
  it. A row belongs to the current plan only if its slot is planned now. "Newest" is taken only
  over those rows.
- `schedule::tick` is the one entry point for handlers E-02 and E-10. It plans, withdraws rows
  outside the plan, decides what is due and names the rows to create. `replan` and `due` are
  removed. A second tick with nothing new returns nothing, so the table does not grow.
- A claim that lapsed reads as a failed attempt due at the moment it lapsed, because nobody
  knows whether its message left.
- A stored retry time holds a reminder back for at most 15 minutes, the longest retry interval.
  A retry time further ahead than that came from a wrong clock and is due now.
- A retry that cannot run before the deadline is escalated at once. At or after the deadline, a
  row that was tried is escalated and a row never tried is cancelled. Nothing is planned after
  the deadline.
- [ADR-0023](ADR-0023-desktop-composition-root-is-plain-rust-with-tauri-behind-a-feature.md)
  names `kotev_deadline::due`. The desktop now calls `tick`.

Mode B (`kotev-domain::policy`, `kotev-ai`, `kotev-app::ports`). These replace the sentence "The
send returns its log record" in ADR-0025:

- A `CloudRequest` takes its system prompt and schema as compile-time text. Only the excerpt
  varies, and the excerpt is what the user confirmed.
- The verified provider record holds its address and model. `CloudClient::new` builds the client
  from that record and refuses an unverified one. The permit carries the record, and the send
  refuses unless the client's record equals it. A stored policy from before this change loads,
  and its provider counts as not verified.
- A permit records when it was made and lives 60 seconds (`PERMIT_LIFETIME_MS`). The send refuses
  an older one, and one dated ahead of the clock.
- The send writes its row through the `ExternalSendLog` port after every check and before the
  request leaves. A failed write stops the send. The caller receives only the output.

## Consequences

- Good, because each of the eight findings has a test that failed first for the reviewer's
  reason. A seeded property test over random sequences of moves, crashes, failed sends, sleep
  and clock jumps found the high finding on its first case before the fix. The agents broke 14
  reminder rules and 18 Mode B rules on purpose, and a test went red for each.
- Bad, because a PC that is off or asleep across the deadline sends nothing, and its rows that
  were never tried are cancelled without a flag on the Authority Desk. The other notification
  layers must cover that case.
- Bad, because the desktop's headless run still ignores the tick's cancel, escalate and create
  lists. The store has no notification rows yet, and its table needs a `deadline_at` column.
- Bad, because nothing in the store implements `ExternalSendLog`, so the desktop cannot offer
  Mode B until that adapter exists.
- Bad, because a policy change inside a permit's 60 seconds is not seen, and a deliberate
  `String::leak` still passes a run-time string as compile-time text. The types stop an
  accident, not a determined caller.
- Bad, because nobody independent has reviewed these fixes. The review that found the eight
  defects did not reach its fifth area, the Final Polish coverage check.
- Open, and needing the owner: whether a recipient who got nothing for the current deadline is
  escalated at the deadline even when no send was tried. Doing so would let one tick with a
  wrong clock escalate the submission-morning reminder for good.

## Confirmation

- Reminders: `e_10_no_owed_reminder_is_lost_and_the_table_settles` and the `e_10_` and `e_02_`
  tests in `crates/kotev-deadline/tests/ticking.rs`.
- Mode B: the `fr_102_` and `c_13_` tests in `crates/kotev-ai/tests/mode_b.rs`, and the
  `compile_fail` examples on `CloudRequest` and `SendPermit`.
