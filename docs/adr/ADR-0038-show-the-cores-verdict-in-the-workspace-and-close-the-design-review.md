---
status: accepted
date: 2026-12-03
decision-makers: engineering lead (an AI agent), at the repository owner's request to close every issue the Impeccable design review left open. The owner has not reviewed this record.
---

# Show the core's own verdict in the section workspace, and close the design review's open findings

## Context and Problem Statement

ADR-0037 fixed the review's main finding with a shortcut. The HSE lead saw "Met" on an expired
pass/fail certificate that blocks the bid, because the `my_section` reply carried no score lines.
The workspace therefore copied one core rule (`expiredClaim`: a "met" claim whose every document
has expired scores nothing, and a pass/fail requirement short of full blocks the bid). With two
copies of the rule, the lead and the Authority could disagree as soon as the core's scoring
changed.

The review also left smaller findings open. A sync from days ago did not say it was stale, and
the desk did not say when the verdict was computed. A deadline passed long ago was counted in
hours. A saved theme flashed at startup. Buttons and chips repeated their classes, and status
chips had no shape. French named zones by their English IANA spelling ("heure de London"). The
development build ran on the real clock, so it never showed the final day or a passed deadline.
A section with no requirements read as neutral. How does the workspace show the core's verdict
and nothing of its own, and how is each smaller finding closed?

## Considered Options

- Send the section's readiness in `my_section`, exactly as the desk receives it: its score lines,
  score, band and gate count, with the band thresholds.
- Add the core's score line to each requirement in the reply.
- Keep the copied rule from ADR-0037.

## Decision Outcome

Chosen option: send the section's readiness in `my_section`. The desk and the workspace now take
it from one function, `App::readiness` in `src-tauri/src/views.rs`, with the same `Rail` and the
same clock. It reuses the desk's `SectionReadinessView` and the Zod `SectionReadinessWire`, so
the contract checks the band against its score and the gate count against the lines, as it does
for the desk. A per-requirement line was rejected: the core scores only a section's own mandatory
and pass/fail requirements, so most other requirements would carry an empty line, and the shape
would differ from the desk's. Keeping the copy was rejected because it is the drift ADR-0037
named.

- **The workspace reads the core's line.** "Blocks the bid" appears when the line blocks the
  gate. The core's reason appears when it qualifies a "met" claim (an expired document, nothing
  attached, the Authority's reason). The header shows the section's verdict chip. `expiredClaim`
  is deleted. Each document still says "expired 31 Jan 2027" with its own date.
- **A stale sync is said in words.** When the last sync is more than 24 hours old, or never
  happened, the header says "Stale" ("Pas à jour") in Caution Amber, and the sync line adds the
  age through `Intl.RelativeTimeFormat` ("11 days ago"). The overall tile says when the core
  computed the verdict, in the user's zone, with the date when it is another day.
- **A deadline passed by a day or more counts days.** "Deadline passed 2 days 3 hrs ago". Within
  24 hours either side of the deadline the countdown keeps hours and minutes.
- **The saved theme is set before the first paint.** `public/theme-boot.js` is a classic script,
  first in the head, before the stylesheet. An inline script would also run in the shell, because
  Tauri adds the SHA-256 of each inline script in the bundled HTML to `script-src` at build time
  (`tauri-codegen` `inject_script_hashes`). A file was chosen because the served CSP stays
  `script-src 'self'` with no hash in it, and the tests run the shipped file as it is. A
  `color-scheme` meta tells the web view that both themes exist.
- **One button and one chip.** `shared/ui/button.tsx` draws every outlined button at the one size
  DESIGN.md gives. `shared/ui/chip.tsx` draws verdict and status chips. A chip needs an icon, so
  no state can show its colour without its shape.
- **French zone cities come from CLDR.** Intl has no exemplar-city API: `timeZoneName:
  "longGeneric"` gives a region, not a city. `apps/desktop/scripts/zone-cities.mjs` downloads
  `cldr-dates-full` 49.0.0 from the npm registry, refuses it unless its SHA-512 matches the
  pinned integrity value, and writes the 158 zones whose French exemplar city differs from the
  English spelling to `src/shared/i18n/zone-cities.fr.json`. A runtime CLDR dependency was
  rejected for its size.
- **The development build runs on the sample's date.** `coreClock()` starts at `SAMPLE_NOW`
  (26 Feb 2027 09:00 UTC) outside the shell build and runs at real speed. The shell build uses
  `Date.now`, and its bundle still carries no sample data.
- **An empty section is a risk.** Its row keeps "Not scored" and adds "No requirements assigned"
  in Caution Amber.
- **The four tile values stay on one line** when the verdict chip wraps at 1024 wide.

## Consequences

- Good, because the interface holds no scoring rule. The lead and the Authority read the same
  line from the same computation.
- Good, because every finding the review left open is closed in code, each with a test.
- Bad, because a requirement shared into a section from another one has no line in the
  workspace: the core scores it in its home section. Its lead sees no blocker for it there; the
  home section's lead and the desk do.
- Bad, because CLDR still keys a few renamed zones by their old names (Asia/Calcutta for
  Asia/Kolkata, Europe/Kiev for Europe/Kyiv). A PC that reports the new name reads the English
  spelling in French. The code marks the limit.
- Bad, because `apps/desktop/.impeccable/design.json` was not regenerated. DESIGN.md now records
  the shared button, the status chips and the new amber states; run `/impeccable document` to
  bring the sidecar level.
- Neutral: the workspace reply now carries the organisation's band thresholds, which the lead
  did not receive before. They are policy, not tender data.
- Neutral: status chips gain the Label type's wide tracking, and the retry button moves from 1rem
  to the body size, as DESIGN.md specifies for every control.

## Confirmation

- `c_05_a_lead_sees_their_section_scored_exactly_as_the_desk_scores_it` (Rust,
  `src-tauri/tests/contract.rs`) and `the_committed_fixtures_are_exactly_what_the_core_replies`,
  with `c_05_gives_the_lead_the_same_score_lines_the_desk_shows_for_their_section` parsing the
  committed fixtures.
- `c_11_refuses_a_workspace_scored_for_another_section` and
  `fr_41_refuses_a_workspace_whose_gate_count_disagrees_with_its_lines` (contract).
- `c_05_a_lead_sees_that_an_expired_certificate_blocks_the_bid_as_the_authority_does`,
  `c_05_the_workspace_shows_the_cores_verdict_even_where_a_date_looks_expired`,
  `fr_41_a_lead_sees_their_section_blocked_with_the_verdict_the_desk_shows` and
  `gives each requirement status a shape as well as its word and colour` (workspace).
- `says stale in words, with the age, once the last sync is more than a day old`,
  `says stale when this PC has never synced` and
  `dates a last sync from another day, so a stale verdict does not look fresh` (shell);
  `says when the core computed the verdict, in the user's zone` (desk).
- `fr_89_counts_a_deadline_passed_a_day_or_more_ago_in_days_and_hours` (format) and
  `fr_89_counts_a_deadline_passed_days_ago_in_days_in_both_languages` (desk).
- `loads the boot script before anything else in the head, as a classic script`,
  `applies the theme the person chose on the last run before the first paint`,
  `leaves the operating system in charge when nothing valid is saved` and
  `starts with the system theme when storage cannot be read` (theme at startup).
- `names a zone's city in the reader's language, as CLDR spells it` (format), and
  `refuses a tarball whose hash is not the pinned one`, `reads one file out of the tarball` and
  `keeps only the French names that the zone ID does not already spell`
  (`scripts/zone-cities.test.mjs`).
- `runs a dev build on the sample tender's own date, at real speed, and the shell on the real
  clock`. After `vite build --mode shell`, "Coastal gas pipeline" appears 0 times in the bundle's
  JavaScript, against once in the development build.
- `flags in words a section with no requirements, as a risk, in both languages` and
  `fr_42_explains_an_unscored_section`, which now closes the drawer with its Close button.
- The desk, the drawer and the lead's workspace were rendered at 1366×768 and 1024×640, light and
  dark, English and French. Nothing scrolls sideways, the four tiles end above the fold, and the
  four tile values start at the same height.
