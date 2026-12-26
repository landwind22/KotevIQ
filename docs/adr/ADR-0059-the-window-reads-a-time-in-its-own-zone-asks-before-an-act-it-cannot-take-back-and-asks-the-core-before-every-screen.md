---
status: accepted
date: 2026-12-26
decision-makers: engineering lead (an AI agent), requested by the repository owner, who has not reviewed this record.
---

# The window reads a time in its own zone, asks before an act it cannot take back, and asks the core before every screen

## Context and Problem Statement

An audit of the desktop interface on 26 December 2026 read every screen and measured the sample build
in Chromium, from 320 to 1,366 pixels wide. The automated rules passed at desktop width. These
problems were outside what they check:

- **The deadline form could record the wrong hour.** It opened with a fixed sample date and zone
  whatever was confirmed, and read the typed time as UTC. A tender that closes at 16:00 in Lagos,
  typed as printed, was recorded one hour late. The form also accepted a new submission method after
  the first confirmation, and the core dropped it without a word.
- **One press did what the app cannot undo.** Release, hand-over, key rotation, revoke, reassign, mark
  inactive, and recording an outcome, which closes the tender, ran on the first click. In Final
  Polish a held `A` key accepted one suggestion after another (C-10). A requirement's status was
  written on each arrow key that passed over it.
- **Refusals were silent** on several Operations and Alerts actions.
- **A locked PC could draw a screen from memory.** The route gate trusted the session in the cache
  (FR-74), so a screen read in the last ten seconds could appear after the core had locked. New
  recovery shares and a passcode stayed in the window's memory behind the lock screen.
- **The links could lead to another tender.** They named the newest tender, not the open one.
- **The PCs to review were never shown.** The take-over proposal lists the PCs first seen after the
  loss, where a PC the thief added would be, and the window dropped the list.
- **The window did not fit a narrow or zoomed screen**, and three maintenance forms, two of them
  destructive, sat above the work on every screen.
- **Windows contrast themes** erased the readiness bars and the mark on the current link.

## Decision Outcome

1. **A typed time belongs to a named zone.** The deadline is read on the tender's own clock and shown
   back in the tender's and the user's zones before it is saved. The form shows what is confirmed, or
   nothing. A time the clocks skip is refused; a time that comes twice takes the earlier one, and the
   form says so. The time of a loss follows the same rules in the PC's own zone, instead of UTC
   milliseconds, and the proposal shows the PCs to review.
2. **The app asks once before an act it cannot take back** and that has no other check. The question
   names the person, PC or tender, and Cancel holds the focus. An act that already needs a typed word
   or two printed shares gets no question. A held key decides one suggestion. A status is saved by a
   button.
3. **The route gate asks the core for the lock before every screen.** The status command does not
   count as activity, so it never delays the idle lock. The lock screen clears every reply read and
   every value sent before it. A screen belongs to one tender: opening another starts it afresh.
4. **Maintenance moves below the work**, under **This PC**, with the same names and typed words.
5. **System settings change token values, never components**: more contrast, contrast themes, touch.
6. **The baseline is WCAG 2.2 AA**, the W3C Recommendation that EN 301 549 V4.1.1 (2 September 2026)
   adopts. No citation of V4.1.1 in the Official Journal was confirmed when this was written, so
   V3.2.1 is still the version to name for presumed conformity. WCAG 3.0 is a Working Draft and is
   not used as a target.

### Consequences

- Good: the recorded deadline is the one the tender prints, and tests hold the zone, the skipped hour
  and the repeated hour.
- Good: the rules that axe cannot see (a label on an ink fill, a system colour for every role, the
  same colours in the window frame and `DESIGN.md`) are tests in `contrast.test.ts`.
- Bad: each act in decision 2 takes one more press.
- Bad: each navigation makes one more local call to the core.
- Bad: a wrong submission method cannot be corrected in the app once the deadline is confirmed. That
  was already so in the core; the form now says it. A correction needs a change in the core.

### Confirmation

`operations.test.tsx`, `final-polish.test.tsx`, `workspace.test.tsx`, `app.test.tsx`,
`format.test.ts`, `contrast.test.ts` and `scroll.test.tsx` under `apps/desktop/src` hold these rules.
The layout was measured in Chromium only. WebView2 on Windows, WebKit, a screen reader and the
packaged shell were not tested.
