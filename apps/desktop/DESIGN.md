---
name: KotevIQ
description: Bid readiness for engineering contractors, drawn like a set of engineering drawings.
colors:
  drafting-film: "#e8edea"
  clean-sheet: "#f7f9f8"
  blueprint-ink: "#12233b"
  pencil-grey: "#45566b"
  hairline-rule: "#b3bfba"
  border-rule: "#6f7f86"
  focus-blue: "#0a58ca"
  go-green: "#156b3a"
  go-wash: "#dceee2"
  caution-amber: "#8a4b00"
  caution-wash: "#f7e8cf"
  nogo-red: "#a11d1d"
  nogo-wash: "#f6dcd8"
  external-violet: "#4b3a8f"
  external-wash: "#e7e3f5"
  night-film: "#0d1522"
  night-sheet: "#142033"
  night-ink: "#e3e9f0"
  night-pencil: "#a8b5c5"
  night-hairline: "#2f3f56"
  night-border: "#7e8da3"
  night-focus: "#8ab8ff"
  night-go: "#7ad69e"
  night-go-wash: "#15301f"
  night-caution: "#f1b762"
  night-caution-wash: "#33260f"
  night-nogo: "#ff928a"
  night-nogo-wash: "#3c1a1a"
  night-external: "#c6b8ff"
  night-external-wash: "#261f45"
typography:
  display:
    fontFamily: "Segoe UI Variable Display, Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Noto Sans, sans-serif"
    fontSize: "1.875rem"
    fontWeight: 600
    lineHeight: 1.15
    letterSpacing: "-0.025em"
    fontFeature: "tnum"
  headline:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Noto Sans, Liberation Sans, sans-serif"
    fontSize: "1.5rem"
    fontWeight: 600
    lineHeight: 1.25
  title:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Noto Sans, Liberation Sans, sans-serif"
    fontSize: "1.125rem"
    fontWeight: 600
    lineHeight: 1.33
    letterSpacing: "-0.012em"
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Noto Sans, Liberation Sans, sans-serif"
    fontSize: "0.875rem"
    fontWeight: 400
    lineHeight: 1.45
    fontFeature: "tnum"
  label:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, Noto Sans, Liberation Sans, sans-serif"
    fontSize: "0.75rem"
    fontWeight: 500
    lineHeight: 1.33
    letterSpacing: "0.015em"
  mono:
    fontFamily: "Cascadia Mono, SFMono-Regular, ui-monospace, Menlo, Consolas, Liberation Mono, monospace"
    fontSize: "0.8125rem"
    fontWeight: 400
    lineHeight: 1.4
    fontFeature: "tnum, zero"
rounded:
  sm: "4px"
spacing:
  hair: "2px"
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button:
    backgroundColor: "{colors.clean-sheet}"
    textColor: "{colors.blueprint-ink}"
    rounded: "{rounded.sm}"
    padding: "0 12px"
    height: "36px"
    coarseHeight: "44px"
  button-hover:
    backgroundColor: "{colors.drafting-film}"
  button-pressed:
    backgroundColor: "{colors.blueprint-ink}"
    textColor: "{colors.clean-sheet}"
  nav-link:
    textColor: "{colors.blueprint-ink}"
    rounded: "{rounded.sm}"
    padding: "6px 10px"
    height: "36px"
    coarseHeight: "44px"
  nav-link-current:
    backgroundColor: "{colors.blueprint-ink}"
    textColor: "{colors.clean-sheet}"
  select:
    backgroundColor: "{colors.clean-sheet}"
    textColor: "{colors.blueprint-ink}"
    rounded: "{rounded.sm}"
    padding: "0 10px"
    height: "36px"
    coarseHeight: "44px"
  verdict-go:
    backgroundColor: "{colors.go-wash}"
    textColor: "{colors.go-green}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: "0 8px"
    height: "24px"
  verdict-intermediate:
    backgroundColor: "{colors.caution-wash}"
    textColor: "{colors.caution-amber}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: "0 8px"
    height: "24px"
  verdict-nogo:
    backgroundColor: "{colors.nogo-wash}"
    textColor: "{colors.nogo-red}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: "0 8px"
    height: "24px"
  verdict-unscored:
    backgroundColor: "{colors.clean-sheet}"
    textColor: "{colors.pencil-grey}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: "0 8px"
    height: "24px"
  external-label:
    backgroundColor: "{colors.external-wash}"
    textColor: "{colors.external-violet}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: "0 6px"
  panel:
    backgroundColor: "{colors.clean-sheet}"
    textColor: "{colors.blueprint-ink}"
    padding: "16px"
  tile:
    backgroundColor: "{colors.clean-sheet}"
    textColor: "{colors.blueprint-ink}"
    typography: "{typography.display}"
    padding: "12px 16px"
---

# Design System: KotevIQ

## Overview

**Creative North Star: "The Drawing Set"**

KotevIQ's people read engineering drawings for a living, so the interface is drawn like one. The
light theme is drafting film and ink; the dark theme is the same drawing at night. Panels are
sheets laid on the film, separated by ruled lines rather than shadows. A blocked bid is hatched
the way a section drawing marks cut material, so the state reads in greyscale and on a
projector. Nothing is decorative: every mark is a line, a word, a number or a state.

Density is a working density. The Authority's home answers the three questions in the first
viewport of a 1366×768 laptop: how long is left (in two time zones), what the verdict is, and
what is missing. Type is the operating system's own face with tabular figures, so numbers line
up in columns and the app ships no font. Colour is held back for state: green, amber, red and
violet each mean one thing, and each always travels with a word and a shape.

The system rejects dashboard theatre: no gauges, no pie charts, no gradients, no glass, no
hero numbers without a source. A number that cannot open its inputs does not belong on screen.

**Key Characteristics:**
- Ruled, flat sheets on a tinted film; depth only for drawers.
- One small radius (4px) everywhere; square panels.
- State colour paired with a word and an icon shape, every time.
- Tabular figures in every number.
- Two complete themes from one token set, each held to WCAG 2.2 AA by a test, and the same drawing
  in a Windows contrast theme and under a request for more contrast.

## Colors

A restrained, cool engineering palette: navy ink on a grey-green film, with four state hues that
never appear without their word.

### Primary
- **Blueprint Ink** (`blueprint-ink`): body text, headings, and the filled state of the current
  navigation item and pressed toggles. Its inverse (`clean-sheet` on ink) is the only filled
  control in the app.

### Tertiary (state)
- **Go Green** (`go-green`) on **Go Wash** (`go-wash`): the GO verdict, met requirements, bars at
  or above the GO threshold.
- **Caution Amber** (`caution-amber`) on **Caution Wash** (`caution-wash`): INTERMEDIATE, partly
  met, in progress, out-of-date material, the offline notice, "Stale" when the PC has not synced
  for a day, and a section with no requirements assigned.
- **No-Go Red** (`nogo-red`) on **No-Go Wash** (`nogo-wash`): NO-GO, BLOCKED, open mandatory
  gates, unmet requirements, a passed deadline, and a form the app refused. The wash also tints
  a whole row or bucket item that is a stopper.
- **External Violet** (`external-violet`) on **External Wash** (`external-wash`): material that
  comes from outside the organisation's own records (FR-60). It is never a state.
- **Focus Blue** (`focus-blue`): the 3px focus outline and nothing else.

### Neutral
- **Drafting Film** (`drafting-film`): the page behind the sheets; hover fill on controls.
- **Clean Sheet** (`clean-sheet`): panels, tiles, the navigation rail, the header, controls.
- **Pencil Grey** (`pencil-grey`): secondary text: labels, clause references, owners, metadata.
- **Hairline Rule** (`hairline-rule`): row separators inside tables and lists.
- **Border Rule** (`border-rule`): panel and control borders, the rail edge, table heads.

The `night-*` tokens are the same roles in the dark theme. `src/shared/ui/theme.css` switches them
on `prefers-color-scheme` unless the person chose a theme (`data-theme` on the root).
`public/theme-boot.js` sets that choice before the first paint, so it never flashes. A test keeps
the colours at the head of this file, the window frame (`theme-color`) and the install splash the
same as the tokens.

Two system settings replace token values, never components:

- **More contrast** (`prefers-contrast: more`): Pencil Grey becomes Blueprint Ink, and each rule
  moves one step darker.
- **A Windows contrast theme** (`forced-colors: active`): every role becomes a system colour, so
  the readiness bar, the chart marks and the current link keep their fill in the person's own
  palette.

### Named Rules
**The Word-Shape-Colour Rule.** A state hue never appears alone. Every verdict carries its word
(GO, INTERMEDIATE, NO-GO, BLOCKED, Not scored) and its icon shape (tick, half disc, cross,
octagon, dashed ring). A greyscale screenshot must still read.

**The One Meaning Rule.** Each hue means one thing across the app. Red is never decoration,
violet is only "external", blue is only focus.

**The Contrast Test Rule.** Every text pair in both themes is listed in
`src/shared/ui/contrast.test.ts` and must pass AA. Add the pair before you use it.

**The Ink Fill Rule.** Text on a Blueprint Ink fill carries `forced-color-adjust-none`. A contrast
theme lays a plate in the page colour behind text, and without the class the label vanishes. axe
does not report it; `contrast.test.ts` does.

## Typography

**Body Font:** Segoe UI Variable Text on Windows, the system UI face elsewhere (with Noto Sans and
Liberation Sans as fallbacks).

**Character:** The window chrome's own face, set with tabular figures. It looks native, costs
nothing to ship, and keeps columns of percentages and dates aligned.

### Hierarchy
- **Display** (600, 1.875rem): the countdown and the four tile values. Only numbers the
  Authority reads first.
- **Headline** (600, 1.5rem): the screen title (tender title, section name). One per screen.
  The BLOCKED banner's word uses the same size at 700 with wide tracking.
- **Title** (600, 1.125rem): panel headings ("Readiness by section", "Action Bucket").
- **Body** (400, 0.875rem): table cells, list items, controls. Quoted tender clauses run to 75ch.
  The countdown's deadline lines use 1rem.
- **Label** (600, 0.75rem, wide tracking for verdicts): chips, gate flags, counts, metadata
  lines.

### Named Rules
**The Tabular Rule.** Every number is set in tabular figures (`font-variant-numeric:
tabular-nums` on the root). Never turn it off for a number.

**The French Width Rule.** Every label must survive French, which runs about 20% longer. Prefer
wrapping a label to truncating it; never truncate a number or a verdict.

## Layout

A navigation rail (13.5rem) on the left that stays in view while the screen scrolls, a header bar
for sync state, language and theme, the screen in the middle, **This PC** below it, and the approved
privacy sentence in a footer. The window's minimum is 1024×640; the design target is 1366×768.

**This PC** holds what an administrator does once in a PC's life: replace the Authority key, wipe
the heritage index, destroy local data. It sits below the work, closed, on every screen.

Below 768px the rail becomes a strip above the header and its links scroll sideways in one row.
Nothing else scrolls sideways except a table or a chart, inside its own frame, down to 320px wide
(WCAG 1.4.10), which is also 1280px at 400% zoom.

The screen column stacks with 20px gaps: title block, countdown line, the BLOCKED banner when
present, the four tiles, then two panels side by side from 1280px (`xl`, 3:2) and stacked below
that. Tiles sit four across from 1024px and two across below.

Spacing steps are 4, 8, 12, 16 and 24px (Tailwind's 0.25rem scale). Panels pad 16px; the main
column pads 24px across and 20px down (16px across below 768px). Interactive rows and controls are
at least 36px tall, and 44px on a touch screen (chips 24px).

### Named Rules
**The Above-The-Fold Rule.** At 1366×768 the countdown, the verdict and the four tiles are fully
visible without scrolling, with the BLOCKED banner present.

**The Wrap Rule.** A field or text block that shares a row is never narrower than 13rem or its
column, whichever is smaller (`min-w-[min(100%,13rem)]`). It wraps; it does not shrink to nothing.

## Elevation & Depth

Flat by default. Sheets are separated from the film by a 1px Border Rule line, and rows by
Hairline Rule lines. Tone, not shadow, carries hierarchy: Clean Sheet panels on Drafting Film.

### Shadow Vocabulary
- **Drawer** (`--shadow-drawer`: `0 20px 25px -5px rgb(18 35 59 / 0.14)` in the light theme,
  `0 24px 32px -4px rgb(0 0 0 / 0.6)` in the dark one): drawers only, over a scrim.

### Named Rules
**The One Lift Rule.** Only a drawer casts a shadow. Panels, tiles, chips and buttons never do, and a
confirmation uses a 2px Border Rule edge instead.

## Shapes

Square sheets and nearly square controls. Panels, tiles and banners have square corners; every
control, chip and label rounds to 4px. Borders are 1px; the BLOCKED chip and banner use 2px.
The BLOCKED banner is framed by a 135° hatch in No-Go Red (3px stroke, 9px pitch).

## Components

### Buttons
- **Shape:** gently squared (4px), 36px tall (44px on a touch screen), 12px side padding, 1px Border
  Rule outline, as wide as its label.
- **Default:** Clean Sheet fill, Blueprint Ink text.
- **Hover:** Drafting Film fill. **Pressed toggle** (`aria-pressed`): filled Blueprint Ink with
  Clean Sheet text.
- **Focus:** 3px Focus Blue outline, 2px offset, on every focusable element.
- **Source button** (workspace): same shape with a page icon; opens the tender document at the
  cited page.
- **One component:** `src/shared/ui/button.tsx` draws every outlined button (the theme toggle,
  Try again, the drawer's Close, the source button). There is one size.

### Confirmation
- `ConfirmButton` (`src/shared/ui/confirm.tsx`) asks once before an act the app cannot take back:
  release a bid, record an outcome (which closes the tender), hand over a tender, rotate its key, mark
  a PC inactive, revoke or reassign a key. The dialog names the person, PC or tender, says what
  follows, and repeats the verb on its button. `ConfirmSubmit` does the same for a form that checks
  its values first.
- Cancel takes the focus, so Enter by habit changes nothing. A click outside does nothing. After the
  act the focus stays with the row or group it acted on.
- An act that asks for a typed word gets no dialog. Two printed shares prove who acts and do not say what
  follows, so a take-over, a new recovery kit and an early deletion ask as well.

### Tasks that open
- `Disclosure` (`src/shared/ui/disclosure.tsx`) holds an act that is not part of a day's work: a
  native `details` with its title as an h3, ruled by Hairline Rule. Closed, it shows only the title. The
  first line inside says when to use it. Its content stays when it closes, so nothing typed is lost.
- A PC goes by its person, role and the end of its ID (`usePcName`). A full device ID is typed only for a
  PC that the directory does not list.
- A refusal says what to do next. An act that has to wait for another says so in place of its form.

### Verdict chips (signature)
- **Style:** 24px tall, 4px radius, 1px border in the state hue, the state wash behind, a 16px
  icon and the word in Label type. BLOCKED uses a 2px border; Not scored uses a dashed Border
  Rule border.
- **Rule:** an open mandatory gate shows BLOCKED whatever the band says; nothing to score shows
  "Not scored", never GO, and the section's row adds "No requirements assigned" in Caution Amber,
  because an empty section is a gap in the bid.

### Status chips (workspace)
- **Style:** the verdict chip's shape and Label type (`src/shared/ui/chip.tsx` draws both) with no
  wash, so a lead's claim never reads as the core's verdict. Each status carries the shape of its
  state: tick for Met, half disc for Partly met and In progress, cross for Not met and Not found,
  dashed ring for Assigned and Awaiting assignment.

### Tiles
- **Style:** four cells in one Clean Sheet strip with a Border Rule outline and rules between
  cells. Label in Pencil Grey body type, value in Display type. A non-zero gate count turns
  No-Go Red.

### Readiness bar (signature)
- A 10px bar on Drafting Film, filled in the section's state hue, with two 1px ink ticks at the
  INTERMEDIATE and GO thresholds that run past the bar's edges, like dimension marks.

### Tables and lists
- Head row in Pencil Grey with a Border Rule underline; rows ruled by Hairline Rule; a row that
  is a stopper is tinted No-Go Wash and flagged with the octagon and the word **Stopper**.
- A percentage is a button with a dotted underline that opens the explanation drawer.
- A list that can hold hundreds of rows shows the first 25 with the total, then **Show 25 more** and
  **Show all** (`useFirstRows` and `MoreRows` in `src/shared/ui/long-list.tsx`). When the last button
  goes, the focus moves to the count. A new filter starts from the top. No list starts filtered.
- `DataTable` needs a `caption`, which names the table. Its frame (`ScrollFrame`) takes a place in the
  tab order, under that name, only while part of the table is out of view.

### Explanation drawer
- Opens at the right edge without motion, up to 48rem wide, Clean Sheet with a Border Rule left edge
  and the Drawer shadow. Title states the claim ("Why HSE scored 37%"), a description states the rule,
  and the table lists every requirement with weight, score and reason, gates first.

### Navigation
- A Clean Sheet rail, the product name at the top in bold, one link per screen the role may
  open, **Organisation** last because it belongs to no tender, the signed-in person at the bottom in Label size. The current link is filled Blueprint
  Ink. Hover fills Drafting Film.
- Opening a screen names the window after it, returns to the top and puts the focus on its heading.
  The first screen of a session leaves the focus alone.
- A list that navigates or saves waits for a button. Moving through its options with the arrow keys
  changes nothing (WCAG 3.2.2).

### External label
- A violet-washed 4px tag with an external-link icon and the word "External", followed by source,
  jurisdiction and effective date.

### Forms
- `Field` (`src/shared/ui/field.tsx`) ties the label, the hint and the alert that refused the value
  (`refusedBy`) to its control. `CodeInput` takes keys, codes and shares; `FileInput` takes files;
  `ZoneInput` lists the IANA zones the system knows.
- A time is typed on the clock of the place it belongs to, named beside the field, and read back
  before it is saved: a deadline in the tender's zone and the user's, a time of loss in the user's. A
  time the clocks skip is refused, and a time that comes twice says which one is used.
- A form never opens with sample values. It shows what is recorded, or nothing, until someone types,
  and a change that arrives by sync shows too. Another tender starts every form afresh.
- Every action reports its outcome, refusals included. `PanelFeedback` keeps the line in view at the
  foot of a panel taller than the window.

### Choice of path (set-up)
- **Set up this PC** opens with one question and three pressed toggles. One path shows at a time, and
  joining, the most frequent, is chosen first.
- A recovery sheet is a Drafting Film block with the share in the system monospace face. Printing gives
  one sheet a page, without the header or the footer. The step that asks for the shares back never shows
  them.

### Forms (enrolment)
- Each field has a visible label, a Pencil Grey hint under it, and, when refused, a No-Go Red
  message in words between hint and control; the control gets a 2px No-Go Red edge and
  `aria-invalid`. Hint and message are its description.
- On submit, a problem summary opens the form: a Clean Sheet panel with a 2px No-Go Red border,
  the octagon and "There is a problem", and one line per problem, each linking to its field.
  It takes focus.
- Keys and codes are set in the system monospace face, codes with wide tracking, so that a
  person reading one aloud keeps their place. The app still ships no font.

## Do's and Don'ts

### Do:
- **Do** pair every state colour with its word and its icon shape.
- **Do** make every number a way into its inputs (a button, a link or an anchor).
- **Do** set numbers in tabular figures and dates through the locale formatters in
  `src/shared/i18n/format.ts`.
- **Do** add a new text pair to `contrast.test.ts` in both themes before using it.
- **Do** show a deadline in the tender's zone and the user's zone, and keep the final 24 hours
  in hours and minutes.
- **Do** keep an honest placeholder ("This screen is not built yet") for unbuilt screens.

### Don't:
- **Don't** use gauges, pie charts, radial progress or sparkline decoration; use bars, a line or
  a timeline.
- **Don't** add shadows to panels, tiles, chips or buttons.
- **Don't** add a spinner for local reads; the store is on the PC. A screen that takes longer than
  400 ms says so in words.
- **Don't** use red, amber, green or violet for decoration or emphasis.
- **Don't** invent a logo, a brand colour, customer names or claims; there is no brand yet.
- **Don't** translate or reword the approved privacy sentence in `src/shared/privacy.ts`.
