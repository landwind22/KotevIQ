# What became of the client's eight refinements

The client sent eight requests in "Proposed Refinements and Clarifications". This page answers each one: what KotevIQ
does now, what it does not do, and what only the client can decide. It describes 28 December 2026.

## Four answers we need from the client

KotevIQ works with the default until an answer comes. Nothing has to be built again for any of them.

| Request | Question | Default |
|---|---|---|
| 3 | Which components are mandatory gates? You wrote that you will send a list | The words of the tender decide: "disqualified", "rejected", "non-responsive" and similar. The Authority enters your list on the Readiness screen, and it applies to the next bids too |
| 4 | One threshold of 90%, or the dual one? | 90% over everything, and every mandatory gate closed. The Authority can switch a bid to the dual rule: gates at 100%, everything else at 80% or more. We recommend the dual rule |
| 5 | Which French word? | "Stopper" in English, "Point bloquant" in French |
| 7 | What do you mean by "open sources"? | Texts from outside your own files: the Reference Library and the online assistant. They can be flagged like any other text |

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
answers for what the buyer receives. Offered passages need a shared folder. The hosted service cannot carry them yet
([gap G-36](production-gaps.md)).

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
release. It reads requirements in English only ([gap G-37](production-gaps.md)).

Record: [ADR-0074](adr/ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md).

### 4. Ready for release at 90%

A bid is ready when its score reaches the rule and every mandatory gate is closed. The app refuses a release that misses
either. Public buyers work the same way: they check mandatory criteria first, each as met or not met, and give points to
the rest
([Treasury Board of Canada](https://www.canada.ca/en/treasury-board-secretariat/corporate/organization/professional-audit-support-services/evaluation-criteria.html),
[World Bank](https://www.worldbank.org/ext/en/what-we-do/project-procurement/rated-criteria)). That is why we recommend the
dual rule. A blanket 90% can hide an open gate, so KotevIQ keeps the gates at 100% under both rules.

Record: [ADR-0074](adr/ADR-0074-a-bid-is-ready-at-90-percent-with-every-mandatory-gate-closed.md).

### 5. "Stopper" replaces "Block Bid"

Every screen says "Stopper" for an item that holds the release. The tender itself is still shown as
"NON-CONFORMING" while a stopper is open.

### 6. Every change at the Final Authority Gate can be traced

A text goes into the bid only with a reason. The trace shows who decided, when and why, the source with its passage, and
what the lead of the section had written in the latest draft. It also holds every other change by hand: a status, a waiver,
a gate, a moved clause. The lead reads what went into the own section. The bid pack that leaves the organisation holds
nothing of it.

The names of the source files stay on the PC of the Authority. The app quotes a draft only when it is a text and not a Word
or PDF file ([gap G-35](production-gaps.md)). What the Authority rejected or took back stays on that PC and
does not move to a new one ([gap G-38](production-gaps.md)).

Record: [ADR-0075](adr/ADR-0075-every-change-after-the-leads-keeps-its-source-its-reason-and-what-the-lead-wrote.md).

### 7. Only the Bid Manager and the Authority challenge the AI

Both can flag a requirement that the AI read wrong and a text that is wrong. An open flag holds the release. The Authority
settles it with a reason: the AI was right, the tender says something else, or it does not belong in the bid. Corrected
words become a new requirement that the lead answers again. Words that were found wrong cannot come back.

A person who checks the source is what the OWASP project
([misinformation](https://genai.owasp.org/llmrisk/llm092025-misinformation/)) and NIST
([AI 600-1](https://nvlpubs.nist.gov/nistpubs/ai/NIST.AI.600-1.pdf)) advise against made-up content. An answer to a question
about the tender cannot be flagged, because the app does not keep it. Each answer shows the clause that it quotes.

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
