---
status: accepted
date: 2026-11-27
decision-makers: repository owner, delegated to the engineering lead
---

# Decide the open rules the second independent review exposed

## Context and Problem Statement

A second independent review ran the reminder, extraction, Final Polish, search, worker and
evaluation code against hostile and awkward inputs. It proved 19 defects by running them and
traced 2 more. Fixing them meant choosing rules the specification does not state: how long a
claimed reminder is held, what a late-confirmed deadline gets, what "each fact appears in a
cited source" means for prose, how fresh a dated fact must be by default, and what a partial
addendum may withdraw. Which rules now hold?

## Considered Options

- Fix each defect with the smallest rule that closes it, state the rule and its limit, and pin
  it with a test that failed first.
- Leave the rule-based engine as it was and rely on the person who confirms each step.
- Wait for a model to do the checking.

## Decision Outcome

Chosen option: fix each defect with a stated rule, because a person confirms only what they are
shown, and a missing reminder or an invented sentence is exactly what they are not shown.

Reminders (`kotev-deadline`, `kotev-domain::notification`):

- A reminder's status stores when its way out opens. A claim lapses after a 5-minute lease, and
  a failure stores its retry time, so a crash cannot strand a reminder and nothing depends on
  memory surviving a restart. A duplicate after a crash is accepted; a miss is not.
- When every planned slot for a recipient and channel has passed and nothing went out for the
  current deadline, the newest slot is sent at once, marked late.
- After a long sleep only the newest missed reminder per recipient and channel is sent. The
  older ones expire.
- The notify HTTP client ignores system proxies. Plain `http` goes only to a loopback or
  private-network IP address. A host name over plain `http` is refused, because a name can
  resolve to a public address away from the office.

Extraction (`kotev-sectionalizer`, `worker`):

- A deadline sentence yields every date and every time it holds as candidates for the
  Authority. A date that reads two ways becomes an empty date that the diff always reports.
  "Midnight" is the start of the stated day, so a wrong guess makes reminders early, never late.
- Deletion and amendment instructions are read only in an addendum, and only when a clause word
  names the clause. A partial addendum replaces or withdraws only what an instruction names.
  Every other row is added, and a row that shares a live clause number is listed for checking.
- An item is never weaker than the lead-in it answers. A row is optional only when "O" is a
  cell of its own, and never when it is marked "M".
- The Word reader writes a table row as one line with its cells two spaces apart, and refuses
  XML nested deeper than 256 elements.
- A question gets a status only from a clause about the same kind of document: "performance
  bond" does not match a "bid bond" clause. An answer is high confidence only when the clause
  holds every content word of the question.
- Quote checking is linear in the page. The word-for-word rule (C-03) is unchanged.

Final Polish, search and Mode B (`kotev-polish`, `kotev-heritage`, `kotev-domain::policy`,
`kotev-ai`):

- Coverage checks prose as well as figures. A named body, client or standard must appear in a
  cited source. A number keeps its multiplier and its unit. A claim fails when fewer than half
  its key words appear in the cited sources.
- Freshness has defaults: prices 90 days, headcount 365 days, certificates with no expiry read
  365 days, project values 1,825 days. A source with no date is stale for any dated fact. The
  Authority can change the limits (FR-92).
- Another client's name is matched without regard to case, accents, spacing, punctuation or a
  trailing legal suffix.
- Folder names compare folded for case and Unicode form. A folder whose name looks personal is
  skipped until the user selects it, with an allow-list for work names such as "Personal
  Protective Equipment".
- A Mode B permit holds the hash of the excerpt the user confirmed, cannot be copied, and is
  consumed by the send. The send returns its log record. The `CloudGenerator` port is removed
  from `kotev-app`, because a port that borrowed the permit could hold neither rule. This
  replaces the C-13 row in [ADR-0007](ADR-0007-rules-held-by-types.md).

Evaluation (`eval`): a mandatory reference counts as found only when its paired extraction is
mandatory and, for a pass/fail reference, pass/fail.

## Consequences

- Good, because each of the 21 findings has a test that failed before its fix, and the agents
  broke 53 of the new rules on purpose and saw a test go red for each.
- Bad, because rules cannot read meaning. A paraphrase that reuses a source's own words to say
  something the source does not say still passes the coverage check. A model or a person must
  catch it.
- Bad, because the stricter checks reject some true statements: a synonym the source lacks, or a
  work folder with a personal-looking word in its name. They fail toward a flagged gap.
- Bad, because the evaluation's numbers did not move. The synthetic tenders hold no Word file,
  no reissue and no "should" inside a mandatory list, so these fixes are pinned by unit tests
  and not by the golden set.
- Open, and needing the owner: the specification says a missed reminder is sent "with a late
  note", while rule C-12 allows no extra wording in an external alert, so "late" reaches only the
  log. Any attempt from the Authority's PC, even a failed one, stops the standby PC from
  sending. Evidence with no expiry date counts as valid for as long as it is attached.
- Open, in the code: the desktop does not yet call `scan_addendum` or show an addendum diff, and
  its headless reminder run neither claims nor records a reminder.

## Confirmation

- Reminders: the `e_10_` and `e_02_` tests in `crates/kotev-deadline/tests/`, and
  `routes_never_send_through_a_system_proxy` in `crates/kotev-notify/tests/routes.rs`.
- Extraction: the `fr_05_`, `fr_06_`, `uc_11_` and `c_03_` tests in
  `crates/kotev-sectionalizer/tests/`, and the table and depth tests in `worker/tests/`.
- Final Polish and search: the `fr_34_`, `fr_92_`, `fr_10_` and `fr_16_` tests in
  `crates/kotev-polish/tests/` and `crates/kotev-heritage/tests/`.
- Mode B: `c_13_a_permit_covers_only_the_excerpt_the_user_confirmed` in
  `crates/kotev-ai/tests/mode_b.rs`, and the `compile_fail` examples in
  `crates/kotev-domain/src/policy.rs`.
- Evaluation: `mandatory_recall_an_engine_that_marks_every_extraction_optional_misses_the_target`
  in `eval/tests/score.rs`.
