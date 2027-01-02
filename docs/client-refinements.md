# What became of the client's eight refinements

The client sent eight requests in "Proposed Refinements and Clarifications". This page answers each one: what KotevIQ
does now, what it does not do, and what only the client can decide. It describes 2 January 2027.

## What is decided, and what we still need from the client

| Request | Question | Answer |
|---|---|---|
| 3 | Which components are mandatory gates? You wrote that you will send a list | **Open.** Until then the words of the tender decide: "disqualified", "rejected", "non-responsive" and similar. The Authority enters your list on the Readiness screen, and it applies to the next bids too |
| 4 | One threshold of 90%, or the dual one? | **Decided on 29 December 2026: the dual one, at 90%.** Every mandatory gate is closed, and everything else scores at least 90%. From 80% a bid is good, and it may not go out yet |
| 5 | Which French word? | **Open, to be checked later.** "Stopper" in English, "Point bloquant" in French until then |
| 7 | What do you mean by "open sources"? | **Decided on 29 December 2026:** libraries, models and public resources that anybody may use for free |

"Mandatory" has two meanings in a tender. A **mandatory gate** can disqualify the bid by itself. A **mandatory
requirement** is every clause with "shall" or "must". KotevIQ reads your word as the first meaning. The second would hold
back almost every bid.

## The requests

### 1. Similar functions for the Bid Manager and the Authority

The Bid Manager has the same desk, readiness screen, win themes, layout check, search of past bids and alerts as the
Authority. For the documents that only the Bid Manager holds, a passage in the search has the button **Offer to the
Authority**. The Authority reads the passage, and a draft for that requirement rests on it first. The button is missing
where a passage could prove nothing: in the documents of other companies and in the reference library. It is also missing
once the bid is released or closed.

Three things stay with the Authority: accepting a text, releasing the bid, and setting the rules of the bid. One person
answers for what the buyer receives. Both shared folders and the hosted service carry offered passages, alert addresses,
standby PC choices, standby delivery credentials, and sealed reminder attempts ([gap G-36](production-gaps.md), closed).

Records: [ADR-0073](adr/ADR-0073-every-open-item-is-due-on-the-submission-deadline.md),
[ADR-0078](adr/ADR-0078-the-bid-manager-can-offer-a-passage-from-the-own-files-and-a-draft-rests-on-it-first.md).

### 2. One due date in all action buckets

Every open item is due on the submission deadline of the tender, for every user, in the time zone of the tender. Nobody
types a date for an item any more. When an addendum moves the deadline, every item moves with it. A reminder comes seven
days before.

Record: [ADR-0073](adr/ADR-0073-every-open-item-is-due-on-the-submission-deadline.md).

### 3. Mandatory gates are defined, identified and captured

A register on the Readiness screen lists every gate of the bid: why it is one, who said so and when, which department
answers it, and whether it is closed. A gate comes from the words of the tender, from your list, or from a person who gives
a reason. Only the Authority can take one away.

The app also names each component of your list that no clause asks for, so that a person looks. This does not hold the
release. It reads requirements in English and French ([gap G-37](production-gaps.md), closed).

Record: [ADR-0074](adr/ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md).

### 4. Ready for release: gates at 100%, everything else at 90%

A bid is ready when every mandatory gate is closed and everything else scores at least 90%. No critical requirement may
stand at 0, and no flag on the work of the AI may be open. The app refuses a release that misses any of these. The Authority can set another score, or one score over everything. The next bids then start with that rule, and
the Authority can change it for each one. Public buyers work the same
way: they check mandatory criteria first, each as met or not met, and give points to
the rest
([Treasury Board of Canada](https://www.canada.ca/en/treasury-board-secretariat/corporate/organization/professional-audit-support-services/evaluation-criteria.html),
[World Bank](https://www.worldbank.org/ext/en/what-we-do/project-procurement/rated-criteria)). That is why we recommend the
dual rule, and it is the default now, with your 90%. A blanket 90% can hide an open gate, so KotevIQ keeps the gates at 100%
under both rules.

Your compliance model is in this score now. The answer to a requirement and its document each count, and a critical
requirement weighs three times as much as a normal one. A bid is ready when it reaches its least score, which is 90%
unless the Authority sets another one for that bid. From 80% to its least score it is good, but not ready yet. It is
neither while a mandatory gate is open, a critical requirement stands at 0, or a flag on the work of the AI is open. The
Readiness screen shows the sums, and [How readiness is counted](reference/readiness-model.md) has the formula and an example.

Records: [ADR-0074](adr/ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md),
[ADR-0080](adr/ADR-0080-the-gates-at-100-percent-and-the-rest-at-80-is-the-rule-of-a-new-bid.md),
[ADR-0082](adr/ADR-0082-readiness-counts-the-answer-and-its-document-and-shows-its-sums.md),
[ADR-0083](adr/ADR-0083-a-bid-is-ready-from-90-percent-and-good-from-80.md).

### 5. "Stopper" replaces "Block Bid"

Every screen says "Stopper" for an item that holds the release. The tender itself is still shown as
"NON-CONFORMING" while a stopper is open.

### 6. Every change at the Final Authority Gate can be traced

A text goes into the bid only with a reason. The trace shows who decided, when and why, the source with its passage, and
what the lead of the section had written in the latest draft. It also holds every other change by hand: a status, a waiver,
a gate, a moved clause. The lead reads what went into the own section. The bid pack that leaves the organisation holds
nothing of it.

The names of the source files stay on the PC of the Authority. Word, PDF, Office, and image drafts are quoted via the
local parsing worker with ephemeral private staging ([ADR-0106](adr/ADR-0106-superseded-policy-detection-worker-draft-quoting-and-ocr-ci-metrics.md),
G-35 closed). On a trusted Authority PC handover, rejected, taken-back, and unreleased accepted decisions
move double-sealed (without source names or passages) to the successor Authority PC
([ADR-0108](adr/ADR-0108-portable-authority-decision-trail-across-handover.md), G-38 closed); un-released
decisions on a lost or stolen PC never leave it before handover.

Record: [ADR-0075](adr/ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md).

### 7. Only the Bid Manager and the Authority challenge the AI

Both can flag a requirement that the AI read wrong and a text that is wrong. An open flag holds the release. The Authority
settles it with a reason: the AI was right, the tender says something else, or it does not belong in the bid. Corrected
words become a new requirement that the lead answers again. Words that were found wrong cannot come back.

A person who checks the source is what the OWASP project
([misinformation](https://genai.owasp.org/llmrisk/llm092025-misinformation/)) and NIST
([AI 600-1](https://nvlpubs.nist.gov/nistpubs/ai/NIST.AI.600-1.pdf)) advise against made-up content. An answer to a question
about the tender cannot be flagged, because the app does not keep it. Each answer shows the clause that it quotes.

"Open sources" are free and public ones, for example a published standard in the Reference Library. A text from one can be
flagged, and so can a text from anywhere else. All libraries and models that KotevIQ needs are open sources too. An online
assistant, text messages and hosted storage cost money, and they are off until somebody sets them up
([ADR-0081](adr/ADR-0081-open-sources-are-the-free-and-public-ones.md)).

Record: [ADR-0076](adr/ADR-0076-only-the-two-who-run-the-bid-call-the-ais-work-wrong-and-an-open-flag-holds-the-release.md).

### 8. Two learning mechanisms

**Submission quality** looks at every released bid, whoever won, and shows the weaknesses that come back in each department,
whether they get better, and what helps. **Winning history** looks only at won and lost bids and shows what they have in
common. Neither reads the data of the other. The Authority can add tenders from before KotevIQ.

Both count, and no AI model is trained. A bidder closes few tenders a year, and
[with few decided bids a pattern is a hypothesis](https://clozd.com/blog/win-loss-analysis-sample-size-considerations). The
app calls a difference clear only when chance can hardly explain it. The records that it keeps are what a trained model would
need later.

Record: [ADR-0077](adr/ADR-0077-our-own-quality-and-the-buyers-verdict-are-learned-from-apart-by-counting-on-the-pc.md).
