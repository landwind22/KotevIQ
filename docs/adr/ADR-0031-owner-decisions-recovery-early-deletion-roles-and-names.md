---
status: accepted
date: 2026-11-28
decision-makers: repository owner, delegated to the engineering lead ("take these decisions and apply most feasible practical ones and update docs", 2026-11-28)
---

# Settle four open questions: who takes over, who deletes early, how a role changes, and what names content

## Context and Problem Statement

The redesign of the event fold (its working files, `design-final.md` and the model reports, are
kept outside the repository under `.audit/evidence/fold-redesign/`) and its first unit ([ADR-0030](ADR-0030-name-every-event-work-pack-and-version-by-its-hash.md))
left four questions for the owner. An executable model attacked three versions of the design and
showed what each answer costs. On 2026-11-28 the owner asked the engineering lead to take the most
feasible practical answer to each and update the documents. The security specification also lists
who holds the recovery kit as an open question for each client, with guidance from KotevIQ.

## Considered Options

For each question, the options the model and the specification put forward:

1. A lost or stolen Authority PC is replaced by a take-over that needs the recovery kit, or by a
   take-over from an Authority device of a higher seat.
2. FR-88's "organisation's digital key" for an early deletion is the recovery kit, or the
   Authority's own key.
3. A key holder's role changes in place in the signed directory, or a role change is a new
   directory entry.
4. Names of content are SHA-256 hashes, or UUIDv7 as rule C-20 says.

## Decision Outcome

1. **Every take-over of the Authority role needs the recovery kit: two of the three shares.** A
   seat take-over let a stolen PC in the top seat erase every checkpoint the Authority's PC had
   written, with no flag, in the model (`model-v3/report.md`, V1 and V2). With the recovery kit as
   the only route, the thief's seizure was refused in 499 of 500 histories and honest PCs saw no
   verdict change. Seats are deleted. The specification already says a lost Authority PC is
   recovered with the recovery kit. A move to a new PC while the old one is still trusted needs no
   ceremony: the old PC writes a hand-over.
2. **FR-88's "organisation's digital key" is the recovery kit.** An early deletion is final and
   destroys the tender on every PC. Two share holders must act, so a stolen PC alone cannot delete
   a tender early. Deletion after the retention period stays automatic, confirmed by a second PC
   whose own clock agrees the tender is due.
3. **A role belongs to a key, and a key's directory entry never changes.** The key ring has one key
   per role seat (C-01, C-02), and a section is owned by a key, not by a person. To change a
   person's role, the Authority retires that person's directory entry for the old key, in the same
   way as for a key holder who leaves, and enrols the person's PC again for the new key. Whoever
   takes over the old role is enrolled for the old key and keeps its sections. No new event type
   is needed. Work done under the old entry stays in each tender.
4. **Names of content are SHA-256 hashes.** ADR-0030's departure from rule C-20 is confirmed. Names
   of parties and local rows stay UUIDv7.
5. **Guidance on who holds the recovery kit** (security specification, open item 5). Give the three
   shares to three different people in three different places: the Authority; a second senior
   person who is not the Authority's deputy on the same PC, such as a director; and a sealed copy
   in the organisation's safe or with its lawyer. Never give two shares to one person or keep two
   in one place. Once a year, check that two holders can be reached within one working day. Each
   client still decides, and this is the default KotevIQ recommends.

## Consequences

- Good, because a stolen Authority PC can neither seize a tender nor delete one early.
- Good, because a role change uses two runbooks that already exist and adds no rule to the fold.
- Bad, because replacing a lost Authority PC, and every early deletion, now needs two share
  holders. If two cannot be reached, a tender whose Authority PC is lost cannot be taken over,
  and nobody can delete a tender early. The once-a-year check exists for that reason.
- Bad, because a compromised recovery key can take over or delete any tender. The kit is the
  organisation's root of trust, as before.
- Bad, because a role change re-enrols the PC for a new key, so the person's PC needs the
  Authority's attention once.
- Decisions 1 and 2 take effect when the new fold lands (unit 2a and 2b). Until then the current
  fold applies, and its runbooks describe it.

## Confirmation

- Decision 1: the property "a valid attested take-over wins" and the scenario tests V1, V2 and N7
  in the new fold's test suite (unit 2a).
- Decision 2: the early-shred tests in the new fold's suite, and the attestation checks in
  `kotev-crypto` (unit 2b).
- Decision 3: the runbook
  [change a key holder's role](../runbooks/change-a-key-holders-role.md).
- Decision 4: the tests ADR-0030 lists.
