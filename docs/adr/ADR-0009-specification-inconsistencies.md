---
status: accepted
date: 2026-11-26
decision-makers: repository owner
---

# Resolve six places where the specification contradicts itself

## Context and Problem Statement

Writing the domain from the specification turned up six places where two parts of it cannot both
be true, or where it leaves a value open. The code has to do one thing in each case. What does
it do, and how does a reader find out?

## Considered Options

- Resolve each case in the code in the way that keeps the stronger privacy or integrity
  promise, record the resolution here, and ask the founders to confirm the open values.
- Stop and wait for a revised specification.

## Decision Outcome

Chosen option: resolve each case and record it here, because each has one reading that keeps
the specification's hard constraints, and waiting would stall the domain that everything else
builds on.

**(a) C-19 and the tender document's name.** C-19 says file paths, file names and chunk text
never appear in sync events. The specification's own replicated `tender_document` table has a
`file_name` column. The code reads C-19 as covering key holders' own source files, meaning
the files Heritage Search finds on a PC. The name of a document in the tender pack itself (the ITT, an
addendum) is the one exception, because every key holder already received that document from
the client. `DocumentAdded.file_name` is the only file-name field in any event.

**(b) Deleting a Work Pack early.** FR-88 lets a client delete a Work Pack at any time. C-15
forbids shredding a tender before its Success Log entry exists. The code records an outcome of
`withdrawn` first, which creates the Success Log entry, and then shreds with the reason
`client_requested`. Retention does not apply to a client-requested shred.

**(c) The key state "Reassigned".** The specification lists Reassigned as a key state. The code
models reassignment as a transition. The old PC loses the key, and the key returns to
`issued`, waiting for activation on the successor's PC (UC-16). It is never a resting state.

**(d) The section status "drafting".** Unpublished work is never synced (FR-86), so the other
PCs cannot know a section is being drafted. `SectionStatus::Drafting` exists only on the
owner's PC.

**(e) Retention after close.** The specification leaves the number of days open ("How many days
after a tender closes should the Work Pack be destroyed?"). The code's default,
`retention_days_after_close: 90` in `OrgPolicy::default`, is a placeholder. A founder must set
it.

**(f) The time zone of the morning digest.** N-01 sends at 07:00 "in the Authority's time zone",
while deadlines are kept in the tender's named zone. The deadline planner takes the Authority's
zone as an input, separate from the tender's zone.

## Consequences

- Good, because each case has one behaviour on every PC, and the reason is written down.
- Bad, because (a) means a tender document's name travels inside the encrypted event. It is
  ciphertext on the Work Pack host, and every key holder already has the file, but it is a
  narrower rule than C-19's text.
- Bad, because (e) ships a number nobody chose. The founders must replace it before the first
  pilot.

## Confirmation

- (a) `c_19_the_sync_event_schema_is_exactly_this_reviewed_field_list` fails if a file-name
  field is added anywhere else. The reviewed list is `crates/kotev-domain/tests/event_fields.txt`.
- (b) `c_15_a_tender_is_shredded_only_after_close_and_retention` and
  `a_shredded_tender_accepts_nothing_more`.
- (c) `uc_16_reassigning_a_key_drops_the_old_pc_and_waits_for_the_new_one`.
- (d) `fr_86_nothing_is_published_from_a_section_marked_private`.
- (e) No test. The value is an open question in section 7 of the specification, and the
  [security specification](../security/security-specification.md) lists it as open.
- (f) No test yet. The deadline planner in `kotev-deadline` owns it.
