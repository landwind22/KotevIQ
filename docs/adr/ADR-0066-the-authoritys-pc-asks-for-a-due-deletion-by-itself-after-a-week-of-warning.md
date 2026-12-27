---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The Authority's PC asks for a due deletion by itself, after a week of warning

## Context and Problem Statement

FR-23 deletes a closed tender when its retention period ends. The rules, the request and the confirmation
were built and tested. Nothing in the app sent the request, so no tender was ever deleted, and the alert
N-18 promised a deletion that did not come.

Three facts shaped the fix:

- A deletion cannot be undone, and a PC can be off for weeks.
- Only the PC that opened the tender confirms, and only when it was never in charge of the tender
  ([ADR-0044](ADR-0044-only-the-creators-pc-confirms-a-retention-shred-a-take-over-names-further-pcs-and-no-key-epoch-is-used-twice.md)).
  So nobody can confirm for a tender that the Authority's own PC opened.
- The closing question said that a retention period starts, not that the tender is deleted afterwards.

## Decision Outcome

1. **Each pass of the Authority's PC asks for the deletions that are due.** A pass runs every minute while
   the window is open, and in the scheduled run. It asks only right after a complete sync. The PC that opened
   the tender confirms on its next sync, by its own clock, as before.
2. **The Authority's PC asks only after N-18 has stood on it for seven days.** The alert appears a week
   before the period ends. A PC that was off until later shows the alert first, and asks a week after that.
3. **The app does not ask when nobody could confirm.** That is so when the PC that opened the tender has been
   in charge of it, or is no longer active in the directory. The alert and the outcomes panel then say
   that two recovery shares delete the tender.
4. **The closing question says what follows:** how many days the tender is kept, and who deletes it. The
   outcomes panel shows the date, and the form is gone once the tender is closed.
5. **A tender with no confirmed deadline has alerts too.** The pass skipped them before.

### Consequences

- Good: `fr_23_the_window_warns_for_a_week_and_then_deletes_a_closed_tender_on_every_pc`,
  `fr_23_a_pc_that_was_off_when_the_period_ended_warns_for_a_week_first` and
  `fr_23_a_tender_the_authoritys_pc_opened_says_that_only_two_shares_delete_it` run the window's own pass
  on four PCs.
- Good: a stolen Authority PC gains nothing. It could send the request before, and the confirmation still
  counts from the other PC's clock.
- Bad: a tender can stay up to a week longer than its retention period, when the Authority's PC was off.
- Bad: a tender stays until both PCs have run. If one never runs again, two recovery shares delete it.
- Bad: the app now acts on the 90 days that nobody has decided yet. The owner decides the number before the
  first real tender is closed, because a close fixes the date of that tender.
