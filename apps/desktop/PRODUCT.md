# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

The interface is a React web app inside a Tauri desktop window (WebView2 on Windows first, WebKit
on macOS second). It is not a website: it runs offline from a local store, and the window is
fixed to the app's own pages.

## Users

- **The Authority** (primary): the person who confirms deadlines, approves the bid and releases
  it, at an EPC, oil-and-gas or infrastructure contractor. They watch every live tender, decide
  Go or No-Go, and review the final draft. They work under deadline pressure and need the answer
  first, not a tour.
- **Department leads** (four to six per tender: HSE, Finance, Technical, Legal and others): each
  owns one section, answers its requirements with evidence from their own files, and publishes
  when ready.
- **The Bid Manager**: runs the bid day to day, assigns and re-assigns requirements, and handles
  addenda.

All of them use ordinary office laptops (1366×768 screens are common), sometimes with poor or no
internet, in English or French.

## Product Purpose

KotevIQ tells a bid team, at any moment, whether a tender is ready to submit, what is missing,
and who owns each gap, and it reminds them of every deadline so none is missed. It reads the
tender documents, extracts the requirements, matches each to evidence the team already has, and
computes a readiness verdict (Go, Intermediate, No-Go, Blocked). Success means no missed
deadline, no disqualifying gap discovered too late, and less time spent assembling a bid.

## Positioning

- **Local-first and private.** Each PC keeps its own files and search index; nothing readable
  leaves it. Only what a person chooses to publish goes to the organisation's shared Work Pack,
  encrypted so that KotevIQ itself cannot read it. The approved wording is fixed in
  `src/shared/privacy.ts`.
- **A verdict you can trust.** Every number opens its inputs: clicking a percentage shows the
  requirements, weights and evidence behind it. A mandatory pass/fail gate blocks Go whatever the
  percentage says.
- **The Authority decides.** Models suggest; they never mark a requirement met, accept text, or
  release a bid. Every insertion is a tracked change with its source one click away.

## Operating Context

- Tenders arrive as PDF and Word documents, with addenda that change deadlines and requirements.
- Deadlines matter in two time zones, the tender's and the user's; the final 24 hours are never
  rounded to "1 day".
- The team works on separate PCs that sync through a shared folder or a hosted Work Pack, so the
  header always shows when the PC last synced, and the app keeps working offline and says so.
- Reminders reach people by in-app alerts, OS notifications, calendar files, email, push and SMS,
  carrying only the tender title, the deadline and the days left.

## Capabilities and Constraints

- Screens (specification, section 2.6): Authority Desk home, Readiness detail, Section
  workspace, Final Polish review, Alerts and delivery, and Pilot metrics — all six screens plus
  the first-run Set up this PC ceremony, the Organisation screen and in-app cited source viewer are built, wired to both
  typed Rust commands and an interactive multi-department synthetic scenario runner in sample
  mode (stripped from `--mode shell` builds).
- The interface reads only from the local store: no spinners for network calls.
- Two languages, English and French, through i18next.
- Light and dark themes on the same accessible components.
- The window may load only the app's own pages; external links open in the system browser.
- A PC that is not enrolled opens on **Set up this PC**, which asks whether to join an organisation,
  start one, or replace a lost Authority PC. Joining shows its public keys to send, then takes the
  Authority's signed directory and the code read aloud (ADR-0039). Starting makes the recovery kit
  first (ADR-0060). It has no navigation rail, because there is no key holder yet.
- **Organisation** holds what belongs to no single tender: the tenders on this PC, the people and
  their PCs, and where Work Packs are kept.
- Undecided: a settings screen is not designed yet.

## Brand Commitments

None yet. The name is KotevIQ. There is no logo, colour palette, typeface or written voice guide.
The incumbent interface is the only visual reference. Future work must not invent a logo,
customer names, testimonials or performance claims.

## Evidence on Hand

- The specification (the PDF at the repository root) with screen wireframes and design rules.
- Sample tender data in `src/bindings/fixtures/` and `src/bindings/memory.ts` (fictional).
- No real customers, testimonials, case studies or measured results exist yet; the evaluation
  harness runs on three synthetic tenders only.

## Product Principles

1. **Answers first.** The countdown, the band and the four tiles sit above the fold on a
   1366×768 screen.
2. **Colour never works alone.** Every band and flag shows its word next to its colour.
3. **Every number opens its inputs.** No figure without the path to its evidence.
4. **Nothing leaves without a person choosing it.** Privacy wording and publish switches are
   explicit.
5. **Plain over clever.** Bars to compare, a line for a trend, a timeline for milestones; no
   gauges, no pie charts.

## Accessibility & Inclusion

WCAG 2.2 AA contrast for every band, flag and text, in both themes. Full keyboard use, including
the Final Polish shortcuts to accept, reject and move on. Respect reduced motion. Every string
translatable to French without layout breaks.
