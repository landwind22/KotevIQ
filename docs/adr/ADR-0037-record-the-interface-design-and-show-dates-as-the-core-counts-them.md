---
status: accepted
date: 2026-11-28
decision-makers: engineering lead (an AI agent), at the repository owner's request to run the Impeccable design review in phases. The owner has not reviewed this record.
---

# Record the interface's product and design rules, and show every date as the core counts it

## Context and Problem Statement

The owner asked for the Impeccable design workflow to be applied to the desktop interface in
phases: product context, design system, critique, audit, then the fixes. Two independent
reviews of the Authority Desk and the section workspace (one design review, one with the
detector, axe-core and rendered checks at 1024, 1366 and 200% zoom) agreed on one finding above
the rest: the HSE lead saw "Met" on the ISO 45001 pass/fail requirement whose only certificate
had expired, while the Authority's desk showed the same requirement scoring 0 and blocking the
bid. The workspace reply carries no score lines, so the interface could not say what the core
had decided. The reviews also found that four of the desk's numbers opened nothing, that a sync
from days ago read as a clock time, that overdue items and the final 24 hours were not said in
words, and that the page scrolled sideways at 200% zoom. How does the interface keep one truth
with the core, and where are its design rules kept?

## Considered Options

- Show the core's verdict in the workspace by sending each requirement's score line in the
  `my_section` reply (a contract change in `src-tauri/src/views.rs` and the Zod schema).
- Derive the one missing reason in the interface from the core's own rule, mark it a shortcut,
  and move to the score line later.
- Leave the workspace as it is and rely on the Authority to chase the lead.

## Decision Outcome

Chosen option: derive the reason in the interface for now, because the contract change touches
the shell crate, which another change was editing at the same time, and the failure is the one
the product exists to prevent. The shortcut is marked in the code and below.

- **One rule, as the core states it.** A "met" requirement with no Authority reason whose every
  document has expired scores nothing (kotev-readiness `explain`), and a pass/fail requirement
  short of full blocks the bid (`Requirement::blocks_gate`). The workspace shows "Blocks the
  bid" and the core's own reason text for exactly that case, and each expired document says
  "expired" with its date.
- **Days as the core counts them.** Every "today" in the interface comes from `tenderToday`: the
  date in the tender's zone, or UTC before the deadline is confirmed, which is
  `TenderState::today`. Overdue items, expired documents and the explanation drawer all use it.
- **Every number opens its inputs (FR-42).** Each desk tile is a button that moves focus to the
  panel holding its inputs; each section percentage's accessible name now carries the visible
  percentage (WCAG 2.5.3).
- **Pressure said in words.** "Overdue, due 1 Mar 2027" in the Action Bucket; "Final 24 hours"
  beside the countdown; a last sync from another day carries its date.
- **The design rules live in two files.** `apps/desktop/PRODUCT.md` records the users, purpose,
  positioning and principles; `apps/desktop/DESIGN.md` records the visual system the code
  already had ("The Drawing Set": ruled sheets, word-shape-colour verdicts, tabular figures, one
  lift for the drawer), with `apps/desktop/.impeccable/design.json` as its machine-readable
  sidecar. No logo, palette, typeface or claim was invented.
- **Smaller fixes.** The theme follows the operating system until the person chooses one; the
  dark theme's drawer scrim darkens instead of lightening; the sync line is a live region; the
  rail moves above the screen below 768px so nothing scrolls sideways at 200% zoom; the gate has
  one name ("open mandatory gate"); French uses typographic apostrophes and spaces.

## Consequences

- Good, because the lead and the Authority now see the same truth about an expired certificate.
- Good, because the desk meets its own rule that every number opens its inputs.
- Bad, because the interface now holds a copy of one core rule. If the core's scoring changes,
  the workspace can disagree with the desk until the copy is changed too. The fix is the
  contract change: send the score line in `SectionWorkspaceView` and delete `expiredClaim`.
- Bad, because the lead still sees no requests addressed to them and no publish step.
- Neutral: the four placeholder screens were not reviewed as designs.

## Confirmation

- `c_05_a_lead_sees_that_an_expired_certificate_blocks_the_bid_as_the_authority_does` and
  `fr_89_a_lead_sees_the_tender_countdown_in_both_zones` (section workspace).
- `fr_42_each_tile_number_takes_the_user_to_its_inputs`,
  `fr_33_every_open_item_is_due_on_the_deadline_of_the_client_and_the_bucket_says_so_once` (since ADR-0073) and
  `fr_89_names_the_final_24_hours_in_words_not_only_in_colour` (Authority Desk).
- `dates a last sync from another day, so a stale verdict does not look fresh` (shell) and
  `reads the calendar date in the zone given, as the core does` (format).
- The Impeccable detector finds nothing in the changed files; on the rendered desk it reports
  only the BLOCKED banner's hatch, which DESIGN.md names as deliberate.
- The critique (23 of 40 before the fixes) and the audit (15 of 20) stay on the machine that ran
  them, in `apps/desktop/.impeccable/critique/` and `audit/`, which the tool keeps out of git.
