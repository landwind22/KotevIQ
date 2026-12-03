<!-- Copied from the working file .audit/evidence/fold-redesign/synthesis/design-final.md, which is
kept outside the repository with the model runs, the candidate designs and the judge's report.
Relative paths such as ../model/report.md point into that folder and do not resolve here. -->


# The event fold, final design (v4): the implementation contract

Status: consolidated by the lead on 2026-11-28 from design.md, design-v2.md and design-v3.md and
three model runs (`../model/report.md`, `../model-v2/report.md`, `../model-v3/report.md`). This
file replaces the four earlier files as the contract. Implementation deviations go in the last
section, with who accepted them.

## Goal

Five to seven PCs fold one log of signed, encrypted events into one tender state. The state is a
function of the set of events held, whatever order or batches they arrived in, including the one
irreversible local act, the purge. No key holder can change which of its own conflicting
statements stands once another PC's reliance on one is in a batch, withdraw or freeze another
PC's work in a batch, or make the purge depend on arrival order. Every rule reads data that the
party it judges cannot steer, or the rule's harm falls only on that party.

## 1. Names (built: ADR-0030)

An event's name is SHA-256 over `Framed("KotevIQ/event-name/v1", [workpack_id, key_epoch,
device_id, content_hash])`, where `content_hash` is SHA-256 of the one canonical payload, which
holds a 16-byte salt. A Work Pack's name is its creation event's name with an all-zero Work Pack
field; a tender's ID is its Work Pack ID. A section version's name is SHA-256 of the sealed
object. Every store key is by Work Pack. Later step: an entity an event makes is named
`Made { by: EventId, n }` and its body carries no ID.

## 2. A statement

`{ author: (device, key, office), own_prev: Option<EventId>, after: Set<EventId>, written_at,
rules: u16, salt, body }`, all inside the hashed payload.

- `after` names the heads the author held, at most 64. `own_prev` names the author device's
  previous event and is in `after`.
- `open` refuses a statement whose author is not listed in the signed directory with exactly that
  device, key and office. Directory entries never change once listed; a role change is a new
  entry. The fold takes no roster.
- `open` refuses a `rules` version the client does not know.
- No sequence number, no logical clock, no author-chosen ID.

## 3. Waiting

An event waits while anything in its causal past is missing. Nothing else waits. An honest draft
names only held events that do not wait. An event whose own previous event waits also waits.

## 4. The sequencer and the spine

- The creation event names the sequencer: an Authority-office device in the directory.
- `HandOver { to }`, written by the sequencer, passes the role to another non-removed Authority
  device. The new chain starts at `to`'s first event that has the hand-over in its past.
- `TakeOver { from, keep }` makes its writer the sequencer and removes `from` from the tender. It
  is valid only if it is attested by the organisation's recovery key (two of three shares), its
  writer is an Authority device not removed in the take-over's own past, and `from` is the
  sequencer in that past. `keep` is an event of `from` in the take-over's past; `from`'s events
  in `keep`'s past stay, every other event of `from` is `Removed`. An invalid `keep` makes the
  take-over invalid. There are no seats and no seat take-over.
- The spine is the sequencer's own `own_prev` chain from the creation to a hand-over or
  take-over, then the next sequencer's chain. Only spine events close batches.
- Two concurrent changes of sequencer (two take-overs, or a hand-over and a take-over): a
  take-over beats a hand-over, then the smaller name wins. The fold reports
  `succession_conflict` with every change its own past accepts but the whole set does not.
- The fold reports `spine_cut` for every take-over that removes a spine event of `from`.
- A fork of the sequencer's chain: the spine follows the branch held, without the other, by more
  distinct non-removed devices, then the branch whose first event has the smaller name. The fold
  reports `anchor_forked`. The losing branch's spine events are ordinary events, and Authority
  acts on it are refused.
- The honest sequencer drafts after the spine tip it sees.

## 5. Authority acts

Closing a tender, approving, confirming or moving a deadline, rotating, handing over, requesting
a retention shred and every other act the specification gives the Authority count only as spine
events. Another device's act is an ordinary refused event.

## 6. Removal

A rotation `{ removed }` counts only on the spine. A device is removed by the first counted
rotation on the spine that names it and keeps exactly the events in that rotation's causal past,
each with the verdict it has there. A rotation entry naming the sequencer is ignored. Removal is
structural: it holds whatever the rotation's own tender verdict. A `Removed` event has no place in
the order, belongs to no batch, is not a head for honest drafts and is not a relier.

## 7. Batches and order

- A spine event's batch is every event in its causal past (itself included) that is not in the
  previous spine event's past.
- A spine event carries `order`: its batch, without itself, in apply order. The fold accepts it
  only if it holds exactly that batch and is a topological order of the links; the spine event
  applies last. Otherwise the fold applies a fallback (topological, then by name) and reports
  `order_invalid`.
- The tail (events no spine event has seen) is provisional, in topological order; among events
  ready together, more distinct non-removed, non-waiting relier devices first, then the sorted
  list of relier device IDs, then the event's own name. The honest sequencer's software builds
  `order` from this provisional order.

## 8. Verdicts, time and standing

`TenderState::apply` runs in that order. A refused event stays an event: a head, nameable,
changing no state. A spine event's time is its own `written_at`. Any other event's time is its
`written_at` bounded below by the latest spine event in its own causal past, other than the
creation event, and above by the spine event that closes its batch; if the bounds cross, the
upper wins. A tail event has only the lower bound. A verdict is `Final` in a batch and
`Provisional` in the tail. Irreversible side effects (an exported submission, an external alert
about an approval) wait for `Final`.

## 9. Shred

- **After retention (FR-23, C-15).** The sequencer's `TenderShredRequested { kind: Retention }`
  is valid in its own causal past only if the tender is closed there, its Success Log entry
  exists and `retention_until` (the close's time in that past plus retention) has passed by the
  request's time. It becomes final when the set also holds a `ShredConfirmed` naming it, from a
  different device that is not removed according to the spine of the confirmation's own past,
  whose own `written_at` is at or past `retention_until`.
- **Early (FR-88).** A request attested by the recovery key is final on its own.
- `Fold::of` returns `shredded: Option<Shredded>`; only the fold makes a `Shredded`, and
  `WorkPackStore::purge` takes one. More events never clear it.
- **Software rule for confirmation.** A PC writes a confirmation only after a pull, and only when
  its own clock is past retention counted from the moment this PC first held the outcome event.
  A PC records its own clock when it first holds each event.

## 10. Reports (they change no verdict)

`forked` (two branches of one device's history: a restore from a backup or a modified client; the
shell asks the device's owner before anyone acts), `contested` (two forked statements of one
author both relied on in one batch), `anchor_forked`, `succession_conflict`, `spine_cut`,
`order_invalid`.

## 11. Service, store and sync

- `execute` and `receive` fold everything the Work Pack holds, never one batch alone.
- Pull skips a held name, opens the rest and stores by Work Pack and name.
- After each listing a PC uploads every event and section object it holds that the listing lacks,
  and the directory it holds. The PC that may grant an epoch grants each slot the listing lacks.
  A PC that fetches bytes no registered device signed for their name sets them aside, so the
  holders put them back (ADR-0042).
- A sync that brings nothing new reads the names held and index entries, never every event.
- Own history: each PC's key store records its last own event that a listing showed as uploaded.
  `draft` refuses only while the store lacks that event. If no PC and no folder holds it, a
  non-sequencer PC may continue without it after a warning. The sequencer's software writes a
  spine event only when it holds that event and has pulled once since it started.
- Clock alert (N-19), never a write block: a PC raises it when the median, over other devices with
  an event it first held in the last 24 hours, of each device's highest (`written_at` minus this
  PC's clock when it first held the event) lies outside minus 60 to plus 10 minutes, or when an
  Authority device's lies outside minus one day to plus 10 minutes. An event written after the
  last time before its arrival that this PC took another PC's event counts as on time; one
  written before counts by how much earlier (ADR-0042).
- The successor's software proposes `keep` as the last event of `from` written before the time the
  person gives for the loss, and the person confirms it.

## 12. Invariants (property tests in the crates)

1. Convergence: any permutation, split and duplication of a set gives the same fold, the same
   store rows and the same tombstone.
2. Monotone shred.
3. Final past: for a spine event `a` and any superset in which no take-over, hand-over or spine
   fork is concurrent with `a`, the order and verdicts of `a`'s past do not change.
4. No self-serving choice: events added by one non-sequencer PC never change a batch's verdicts or
   order, never make a held event wait, and never move one of its own events ahead of another
   device's relied event.
5. Removal keeps the past, with an ordinary refused event of the removed device before the
   rotation.
6. Liveness: waiting if and only if the past is missing; with an honest sequencer and honest
   syncing, every honest event becomes Final.
7. No cascade.
8. One name, one content.
9. Cost: link visits stay under a fixed multiple of events times 64; a confirmation storm and a
   take-over storm stay near linear.
10. An attested take-over, when valid, wins.

## 13. What it still cannot do

- An author that shows different copies to different PCs before they sync can cause honest work
  built on the losing copy to be refused.
- The sequencer chooses the order inside every batch it closes.
- A sequencer that forks its chain can change Final verdicts on the losing branch; it is always
  flagged.
- Two concurrent changes of sequencer can change Final verdicts; flagged.
- A colluding member, or a member whose own clock is also wrong, can confirm a retention shred
  early.
- Whoever can delete from the folder can delay finality for as long as they keep deleting.
- One deletion before anyone pulls an event, plus an honest restore older than that event, loses
  the event.
- A wrong sequencer clock can move deadlines until someone acts on the clock alert.
- A compromised recovery key can take over any tender.
- Removal is per tender: a tender nobody rotates keeps accepting a stolen non-sequencer PC's
  events.

## 14. Deletions from today's code

`EventMeta::seq`, `hlc` and the module, `prev_event_ids` (replaced by `own_prev` and `after`),
`KeyEpochRotated::cut_offs` and `CutOff`, `cut_offs`, `ancestors`, `Removal`, `displaced`,
`built_on`, `Roster`, `RosterSource`, `active_authority`, `RosterEntry::active`, `Authoring`,
`Fold::seqs` and `Fold::clock`, `MAX_CLOCK_AHEAD_MS` and the hold in `receive`, the errors
`SequenceReused`, `ClockNotIncreasing`, `ClockExhausted`, `TenderExists`, and ADR-0024 rules A, B
and D.

## 15. Decisions (owner, delegated, 2026-11-28, ADR-0031)

- Every take-over needs the recovery ceremony (two of three shares). No seats.
- FR-88's "organisation's digital key" is the recovery key.
- A role belongs to a key; a key's directory entry never changes; a role change moves the person
  to the new role's key.
- Names of content are SHA-256 hashes (ADR-0030).

## 16. Implementation reconciliation

(Deviations accepted during implementation, with their source.)

Unit 2a (the fold, by the unit 2a delegate, 2026-11-28; none yet accepted by the lead). Code:
`crates/kotev-domain/src/fold.rs` and `state.rs`; tests `crates/kotev-domain/tests/fold_*.rs`.

1. **One version field.** The payload's `v` is renamed `rules` (`RULES_VERSION = 1`); `open`
   refuses any other. There is no separate body schema version.
2. **`order` is a payload field of every statement**, empty unless the sequencer's software
   wrote it. The fold reads it only for spine events.
3. **The author's office is a payload field** (`office: Role`). `open` checks `(device, key,
   office)` against the directory through a new `kotev_crypto::Offices` trait: a device not
   listed is `UNKNOWN_DEVICE` (a later directory may list it), listed otherwise is
   `WRONG_AUTHOR` (final). `RecordedEvent::author()` builds the actor the fold judges.
4. **Devices a body names.** `open` also refuses a `TenderCreated` whose `sequencer`, or a
   `HandOver` whose `to`, the directory does not list as an Authority device
   (`NOT_AN_AUTHORITY_DEVICE`, or `UNKNOWN_DEVICE`). The fold puts only Authority-office events
   on the spine, so a forged hand-over stops the spine instead of passing it on.
5. **Directory entries never change once listed** is enforced in `enrolment::adopt`: a newer
   directory that drops a listed device or changes its keys, licence key or office is refused
   (`ENTRY_CHANGED`); only the status may change. A re-pin (`enrol` with a new Authority key)
   is not checked this way.
6. **`TakeOver { from, keep: Option<EventId> }`, and what it cuts.** `None` keeps nothing
   `from` wrote as the sequencer; the contract names `keep` as an event, and a sequencer lost
   before it wrote anything has none. A take-over never removes the spine event that began
   `from`'s tenure (its own take-over, or the hand-over or creation before its chain) or that
   event's past: it cuts only what `from` wrote as the sequencer. Without this, a later
   take-over with an early `keep` removed the earlier take-over it relied on, which left a
   removed event on the spine and broke invariant 3 (found by the deep property run). The
   creation event is therefore never removed, which matters when the creator is the
   sequencer, as in the model. A take-over whose writer is `from` is not valid.
20. **Invariant 5's verdict half** is tested under invariant 3's premise (no change of
    sequencer or spine fork concurrent with the rotation). The removal half, that nothing in
    the rotation's past is removed, is tested without a premise. The model's own run showed
    removal-past failures only with hostile sequencers and take-overs.
7. **Attestation** is `RecordedEvent::attested: bool`, outside the name. `open` sets `false`
   until unit 2b; the testkit sets it. Copies of one name are merged by OR, so the fold does
   not depend on which copy came first. `Fold::draft` checks take-overs and early shreds as
   attested, because they are drafted for the ceremony; unattested ones are refused
   `NotAttested` when folded.
8. **Shred state.** A request changes no `TenderState`. `ShredConfirmed` applies when the
   tender is closed; its effect is only through the shred predicate. When `Fold::shredded` is
   `Some`, the fold sets the tender's status to `Shredded` and `shredded_at` to the request's
   time, so read models show it while a purge waits for an upload.
9. **The proof travels in `Commit::fold`** (`fold.shredded`), one source, rather than as a
   second field; `kotev-store`'s purge takes `&Shredded`, which only the fold can make.
10. **Tombstone time** is the time of the final request with the smallest name, in the fold of
    that request's own past. Its existence converges by invariant 2; its time can differ
    between two PCs only if the set holds two final requests and they purged on different
    subsets.
11. **Shred cost.** A request its own past must refuse is not folded (an early one needs the
    Authority office and the attestation, a retention one must be on the spine of its own
    past). Each remaining request folds its own past once. `Fold::link_visits` counts this
    fold's own graph links, as the model's metric did, not those sub-folds.
12. **Memory.** The fold keeps each event's causal past as a bit set: N squared over 8 bytes,
    12.5 MB at 10,000 events. A take-over storm of K concurrent attested take-overs costs K
    squared cheap scope checks (measured: 200 confirmations plus 200 take-overs fold in
    0.12 s in a debug build).
13. **Removed events are not judged**, so `rejected()` and the pull and receive reports no
    longer list a removed PC's later events. Whether the shell tells the user about them
    (N-17) is the lead's call.
14. **Drafting.** `Fold::draft` names `own_prev` as the spine tip when the drafter is the
    sequencer and the tip is its own event (section 4, "drafts after the spine tip"), else its
    newest own tip; `after` is `own_prev`, the spine tip if it is a head, then heads by name up
    to 64. The sequencer's and a take-over's `order` is the provisional order cut to the batch
    the new event closes (for a take-over, after `from`'s events outside `keep` leave).
15. **Reports, readings.** `contested`: two events of one device in one batch, neither on the
    other's `own_prev` chain, each relied on inside that batch by another device (the model
    restricted this to document bodies with one key). `spine_cut`: the spine events `from`
    would have from the take-over's start point without it, minus what `keep` keeps.
16. **Errors.** Added `NotSequencer` (an Authority act off the spine) and `NotAttested`. A second
    `TenderCreated` in a Work Pack is refused `WrongTenderState`, since `TenderExists` is
    deleted. `UnknownAuthor` is deleted too: nothing reads a roster.
17. **Store.** Migration `0008_fold.sql` drops `sync_event.hlc`. Events stored under the old
    statement shape do not parse, as with 0007.
18. **What is still out until unit 2b, seen end to end.** A lost sequencer PC cannot be replaced
    across PCs: the new PC's rotation is refused `NotSequencer`, and its take-over needs the
    attestation `open` does not read yet (UC-13 end to end now stops there). An early shred
    (FR-88) cannot become final across PCs for the same reason. The desktop `App::shred` writes
    the request and purges once the set shreds; `App::confirm_shred` writes a confirmation with
    no clock rule yet.
19. **Model scenarios under no seats.** N5 (sequencer clock behind at the close) still shreds
    in the fold; the 2b confirmation rule stops honest PCs. N6: a thief holding the sequencer
    can rotate the successor's device out, so that device's take-over is invalid; a device the
    thief has not removed must write it. V5 and V6 (the T7 write guard) do not apply.

Fold fix after the second independent review (by the fold-fix delegate, 2026-11-28; none yet
accepted by the lead). Findings: `../../review-fold2/findings.md`. Evidence, red and green runs,
cost tables, the differential runs and the mutation check: `../../fold-fix/`. Each entry names
the earlier entry it changes.

21. **A stale change of sequencer never counts (finding 4).** A take-over that a change of
    sequencer the spine already accepted has in its past lost there and is not accepted later.
    Every chain event has its tenure's start in its past, and every earlier segment is in the
    past of the change that ended it, so with this rule no spine event is in an earlier spine
    event's past and every event is judged exactly once. Checking only the latest change is
    not enough: the spine need not be causal, since a take-over can rest on a hand-over that an
    accepted take-over beat (see 23). Contract reading: when the last change of sequencer saw
    all the others, it wins. Its writer
    took over knowing them, through the recovery ceremony, and its batch is the one its own
    software ordered from a view in which the others had lost. In the reviewer's r1 the spine is
    `[c, t1, t3]`, A3 is the sequencer, A4's take-over and close are refused `NotSequencer` once
    in A3's batch, and A4's take-over is reported in `succession_conflict`. The model has this
    rule as switch `f4`.
22. **A take-over whose kept chain removes its own writer does not count (finding 5).** The
    walk follows what the take-over keeps of `from`'s chain; if a rotation there removes the
    take-over's writer, the walk undoes that take-over and tries the next valid one. So no
    removed device is the sequencer and no removed event is on the spine. This is the case where
    the take-over's own past picks the other branch of a fork of the thief's chain, so the
    writer is not removed there, while `keep` names the rotation. The model has it as switch
    `f5`.
23. **Drafting names every device's newest event first (finding 1; changes 14).** `after` is
    `own_prev`, the spine tip (a head or not), each other device's newest event that neither
    waits nor is removed (of its own tips, the latest in time, then the larger name), then heads
    by name, up to 64. Section 2 says `after` names heads; a device's newest event can be in the
    past of another head, and naming it anyway is what keeps one insider's heads, or an insider
    event that names another PC's event and is then crowded out, from keeping that PC's work out
    of the next batch. A removed device's newest kept event counts too: the spine tip need not
    have it in its past (A2's take-over beats A1's hand-over to A2, and A3's take-over from A2
    rests on the hand-over), found by the deep property run and kept as
    `an_honest_draft_names_a_removed_devices_kept_spine_event_the_spine_tip_never_saw`. The
    bound is the number of devices that ever wrote to the tender: at most seven active, plus
    replaced PCs. Past 62 such devices the tips are cut in device order.
24. **`contested` in linear time (finding 2; changes 15).** One depth-first pass numbers each
    device's `own_prev` tree; `a` is on `b`'s own chain when `b`'s entry lies in `a`'s range. Per
    batch and author the relied events are sorted by entry; the run from the first while the last
    lies within it is one chain, and the rest is reported: the same set the pairwise rule gave.
    Reliance: the spine event relies on every member another device than the batch's sequencer
    wrote; the sequencer's own members are relied on when another device's member of the batch
    has them in its past, found by one reverse pass over the events the batch first holds,
    removed ones included.
25. **The attestation at the store and in `receive` (finding 3; changes 7).** `receive` takes a
    copy of a name it holds when that copy is attested and the held one is not, within one batch
    too, and commits the fold of everything again; `ReceiveReport::stored` lists that name. Both
    stores keep the attested copy. SQLite: migration `0009_attestation.sql` lets trigger T-01
    allow one change of a stored event, `attested` from false to true with everything else
    equal. Pull still skips a name the store holds before opening it, so unit 2b must bring a
    later attestation of a held name to `receive` by a path that does not skip it.
26. **A request that can never be final is not folded (finding 6; changes 11).** A retention
    request folds its own past only when a confirmation names it, has it in its past and comes
    from another device and another key. This changes no result: such a request can never be
    final. `Fold::link_visits` now counts the requests' folds, so invariant 9's storm test sees
    them (`i9_a_storm_of_requests_nobody_confirmed_is_never_folded_again`).
27. **Memory and a removed member's flood (finding 7; changes 12).** The fold keeps a causal-past
    bit set only for an event a rule reads it of: an Authority-office event (a spine candidate,
    every change of sequencer and every request), a confirmation, a creation and an event a
    take-over keeps. Any other past is dropped once its last child has its own. A removal is what
    the device keeps (a rotation's past, or a take-over's tenure start and `keep`), read per
    event, not a bit set marked per event. `fork_pick` counts holders in one forward pass. Nothing
    stored or opened changed, so no honest event waits more. Measured in release, three runs per
    side, median: honest 50,000 events 3.27 s and 335 MB of fold memory before, 0.33 s and 51 MB
    after; 40,000 events of a rotated-out member on 10,000, 0.59 s and 331 MB before, 0.25 s and
    36 MB after. Limits: memory is about (Authority-office events, confirmations and kept events)
    times N over 8 bytes, so a removed device that writes Authority-office events still costs N
    bits for each; time still computes every event's past once while building, about N times N
    over 64 words of unions.
28. **Storm limits that stay (finding 7).** Each confirmation that passes the cheap checks and
    comes from a device removed in its own past costs one walk of the spine of its own past;
    each off-spine change of sequencer costs one walk in the `succession_conflict` report; each
    attested take-over costs one walk of its own past. Measured: about 135 microseconds per
    refused confirmation at a 957-event spine (4,000 on 20,000 events: 2.68 s and 145 MB before,
    0.79 s and 42 MB after; linear in K up to 8,000). Acceptable for now: a confirmation storm
    costs only while a valid retention request has no counted confirmation, and the first one
    makes every PC purge; a take-over storm needs the recovery key. What would close it: when no
    fork is in scope a walk reads only the Authority-office events and creations in its scope, so
    walks of scopes that hold the same ones are the same and can share one result.
29. **`enrol` keeps every listed entry (finding 8; changes 5).** Enrolling again under the pinned
    key and a confirmed re-pin both refuse, with `ENTRY_CHANGED`, a directory that drops a device
    the pinned directory lists or changes its keys, licence key or office. A replacement
    Authority PC's directory must keep the old Authority PC listed, inactive. The sync test
    helper `host_directory` now does so.
30. **The tenure starts at an accepted change (finding 10; changes 6 and 14).** `tenure_start`
    stops at a change of sequencer the spine accepted, not at any take-over body, so a refused
    take-over body on a thief's chain no longer makes the successor's honest `order` invalid.
31. **Finding 9, admitted (changes 10).** The tombstone keeps the time of the smallest-named
    request that is final in the set a PC purged on. Two PCs keep different times exactly when
    the whole set holds two or more final requests with different times in their own pasts, and
    one PC purged on a part whose smallest-named final request is not the whole set's. The usual
    case is the sequencer's software retrying a retention request (the reviewer's r4,
    `with_two_final_requests_the_tombstone_time_is_that_of_the_request_the_pc_purged_on`). Not
    fixed: a PC that purges never sees later requests, so a time read from a request can always
    differ; only events every final request shares (the creation, or a close they share) give
    one time on every PC. Taking the earlier of the request's time and `retention_until` would
    make retries on one close agree, but it shows the end of retention as the shred time, which
    is the lead's call. The 2b software should write a retention request only when none is
    pending.
32. **Finding 11, admitted.** A confirmation counts when its device is not removed by the spine
    of its own past, so a removed device's confirmation that does not have the rotation in its
    past still makes a retention shred final. This follows from invariant 2: a PC that purged on
    a set without the rotation cannot undo it. To close it, a confirmation would count only once
    a spine event valid in its own past has it in its past. That is monotone, and an honest
    sequencer that wrote the rotation never names the removed device's later events. The cost is
    one more sequencer round before every retention shred is final, and one more walk per
    confirmation.
33. **Harness changes, for the record.** The cost harness (`review_cost.rs`) prints the peak
    memory before the fold, so the fold's own memory is the difference; the copy used is
    `../../fold-fix/review_cost.rs.used`. The model `../../fold-fix/diff/model4.py` is the
    reviewer's with entries 21 and 22 added as switches `f4` and `f5`, on by default.

Unit 2b (the recovery attestation, re-upload, own history, clocks and reports, by the unit 2b
delegate, 2026-11-28; none yet accepted by the lead). Brief: `../unit-2b-brief.md`. Evidence,
red runs on main, the variants they ran and the mutation check: `../../unit-2b/`.

34. **The attestation's form.** An Ed25519 signature over `Framed("KotevIQ/recovery-attestation/v1",
    [event name])` by a signing key derived from the recovery key (seed SHA-256 of
    `Framed("KotevIQ/recovery-key/attesting/v1", [key])`). `RecoveryKey::attest` makes it. Its
    public half is the second half of `RecoveryPublic`, which the signed directory already lists
    and now serialises as `{"agreement":…,"attesting":…}`; the Authority signs both halves.
    Directories signed before this unit do not parse. `RecoveryKey::agreement_public` is
    renamed `public`. `RecoveryKey::recover_listed` checks two shares against the listed public
    key, because the desktop holds no fingerprint.
35. **It travels inside the author's envelope, under the author's signature** (changes 7 and
    25), as an optional field `attestation` before `signature`, not as an object of its own. No
    copy of a name can lack it unless its author made one, so a later attested copy of a held
    name does not arise from honest software, and pull still skips a held name (brief item 9,
    first half: closed by this, not by a second fetch path). A host sees that an envelope
    carries one. A forged or missing attestation opens the event unattested; it is not refused.
36. **`open` reads the recovery key through `Offices::recovery`**, a trait method whose default
    is `None`; only `VerifiedDirectory` answers. A bare list of devices attests nothing. In
    production only `open` gives another PC's event an attestation.
37. **`RecordedEvent::attested: bool` is `attestation: Option<Attestation>`** (a 64-byte value in
    `kotev-domain::ids`; `attested()` reads it), so the ceremony PC keeps the signature and seals
    it at push. One event has one attestation, so merging copies keeps the one that has it.
    Migration 0010 rewrites T-01 for `$.attestation`; events stored with the old flag read as
    unattested.
38. **The recovery key never changes once pinned** (adds to 29). `adopt`, enrolling again and a
    confirmed re-pin refuse a directory whose recovery key differs from the pinned one
    (`RECOVERY_KEY_CHANGED`). Without it a stolen Authority PC could sign a directory listing a
    kit of its own and attest its own take-over. Replacing the organisation's kit is not
    supported: every PC would have to enrol again. Lead's call.
39. **The ceremony.** `WorkPackService::execute_attested`; `WorkPackSync::take_over` and
    `request_early_shred`; desktop `App::take_over`, `request_early_shred`, `hand_over`,
    `proposed_keep` and `continue_without_own_event`. `App::shred(reason)` is replaced by
    `request_retention_shred` and `request_early_shred`. A take-over does not rotate the key by
    itself; the successor rotates next with no device named (the take-over already removed
    `from`, and the new key reaches only active devices). The desktop has no command to recover
    keys with the kit or to re-pin with confirmation, so the UC-13 end-to-end test is in
    `kotev-sync`. `proposed_keep` is `from`'s non-waiting event with the latest `written_at`
    before the loss time; a thief that back-dates its events is caught by the person's
    confirmation only.
40. **First-held times.** `sync_event.first_held_at`, from `Commit::held_at` (this PC's clock) on
    insert; T-01 forbids changing it. Rows from before this unit have none, and a confirmation
    that needs one waits.
41. **The confirmation rule** (`WorkPackService::confirm_retention_shred`): the request is Final,
    another device and another key wrote it, this PC has not confirmed it, and this PC's clock is
    at or past both the close's first-held time plus `retention_days` and the close's own
    `retention_until`. The second bound is added: the fold counts only a confirmation written at
    or after `retention_until`, so before it a confirmation would be wasted. The software writes
    it by itself: `App::sync` after each pull, and the headless `--deliver-due` run now syncs
    first. `App::confirm_shred` pulls, then runs the rule.
42. **Re-upload.** The store keeps the envelope of every event it holds (`sync_envelope`, purged
    with the tender): push keeps what it put, pull keeps what opened. After each listing, pull
    puts back every held event and section file the listing lacks; an own event with no kept
    envelope is sealed again. Key grants and directories are not put back.
43. **Own history.** Port `OwnHistory`. The desktop keeps the record in the OS key store
    (`SecretName::OwnHistory`) and "pulled since start" in memory. The guard is in
    `WorkPackService::write`, so it holds for every local event: `OwnHistoryBehind`,
    `OwnEventWaits`, and `NotPulledSinceStart` for the sequencer only. A listing moves the record
    only forward along the PC's own chain. Limits: on Windows the DPAPI blobs are in the data
    folder, so restoring the whole folder rolls the record back too; after a restart the
    sequencer cannot write, even offline, until it pulls.
44. **N-19's reading.** As the contract and the model's S-C: per PC, each other device's freshest
    arrival (`written_at` minus first-held) among events first held in the last 24 hours, the
    median over devices (the mean of the two middle values for an even count), across every
    Work Pack the PC takes part in; raised outside minus 60 to plus 10 minutes. It flags this
    PC's own clock against the others. A single sequencer a month behind raises it on another PC
    only when the sequencer is at least half of the devices that wrote there in the last day; the
    end-to-end test has only the sequencer writing in that day. On the sequencer's own PC it rises
    once it holds others' events written while its clock is wrong. `SyncReport::clock_offset_ms`
    and `raises_n_19`; it blocks nothing.
45. **Reports** (changes 13). `ReceiveReport` and `PullReport` carry `removed`, a removed PC's
    new events, and `reports`, the fold reports new or changed since the batch
    (`Reports::new_since`). `SyncReport::raises_n_17` raises for both, so a take-over's
    `spine_cut` and `succession_conflict` alert every PC once.
46. **Brief item 8** was done by 29; this unit adds the recovery key to it (38).
47. **Brief item 9, second half.** The retention request is written only when no request is
    applied, which `App::shred` already did on main; with the own-history guard a restored
    sequencer cannot write a second one either. Its test is a guard and passes on main.
48. **Errors.** `AppError::{OwnHistoryBehind, OwnEventWaits, NotPulledSinceStart}` map to the
    shell's `Unavailable` (each clears after a sync), so the interface contract did not change.
