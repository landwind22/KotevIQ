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
- `TakeOver { from, keep }` makes its writer the sequencer. It is valid only if it is attested by
  the organisation's recovery key (two of three shares), its writer is an Authority device,
  `from` is the sequencer in the take-over's own past, and `keep` is none, an event of `from` or
  a spine event, in that past; anything else makes it invalid. A take-over belongs to `from`'s
  tenure in its own past, never to an earlier tenure of `from`. A removal counts against the
  writer only if the take-over keeps it: a rotation or take-over on the spine after the point the
  take-over cuts back to does not count, in its own past or in the whole set. There are no seats
  and no seat take-over.
  - `keep` none, or within `from`'s tenure: `from` is removed. It keeps the spine event that
    began its tenure, `keep` and their pasts; every other event of `from` is `Removed`.
  - `keep` a spine event before `from`'s tenure: everything on the spine after `keep` is cut, and
    the removals made there are undone. Every device that held the sequencer role after `keep`,
    `from` included, is removed and keeps every batch up to `keep`. This is the organisation's
    root of trust acting, so a take-over may cut back across an earlier take-over it saw, and
    only across one it saw: two concurrent take-overs already have a winner.
  - The writer is `from`, or held the role after `keep`: it is not removed but re-anchors. Its
    events outside what it keeps that do not have the take-over in their past are `Removed`.
    A re-anchor within the tenure needs the spine event that began the tenure in its past. A
    sequencer whose last own event is lost everywhere re-anchors this way.
  - The take-over is sealed under the key epoch of the state it leaves.
  - `TakeOver { removed }` names further devices to remove with the same cut. Each leaves as
    `from` does and keeps what `from` keeps, or every batch up to `keep` when the take-over cuts
    back. An entry naming the writer is ignored.
- The spine is the sequencer's own `own_prev` chain from the creation to a hand-over or
  take-over, then the next sequencer's chain. Only spine events close batches.
- Two concurrent changes of sequencer (two take-overs, or a hand-over and a take-over): a
  take-over beats a hand-over, then the smaller name wins. The fold reports
  `succession_conflict` with every change its own past accepts but the whole set does not, other
  than one an accepted change has in its past.
- The fold reports `spine_cut` for every take-over that cuts a spine event, with those events,
  never the take-over itself or an event built on it.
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

A rotation `{ new_epoch, removed }` counts only on the spine. Its epoch is above the tender's,
and no rotation in its own past, removed or refused, named it; epochs may be skipped, so a key
epoch a take-over cut is never used again. A device is removed by the first counted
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
  request's time. It becomes final when the set also holds a `ShredConfirmed` naming it from
  the device that wrote the creation, with another key than the request's, not removed according
  to the spine of the confirmation's own past, never the sequencer on the spine of the request's
  own past, and whose own `written_at` is at or past `retention_until`. A thief holding the
  directory key can list a device under any key; only the creation names a device it cannot add.
- **Early (FR-88).** A request attested by the recovery key is final on its own.
- `Fold::of` returns `shredded: Option<Shredded>`; only the fold makes a `Shredded`, and
  `WorkPackStore::purge` takes one. More events never clear it.
- **Software rule for confirmation.** Only the PC that wrote the creation confirms. It writes a
  confirmation only after a pull, and only when its own clock is past retention counted from the
  moment this PC first held the outcome event.
  A PC records its own clock when it first holds each event.

## 10. Reports (they change no verdict)

`forked` (two branches of one device's history, among events not removed: a restore from a
backup or a modified client; the shell asks the device's owner before anyone acts),
`contested` (two forked statements of one author both relied on in one batch),
`anchor_forked`, `succession_conflict`, `succession_unchecked` (the changes of sequencer a capped
`succession_conflict` did not check), `spine_cut`, `order_invalid`.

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
  written before counts by how much earlier (ADR-0042). For an even count of devices the median
  is the middle value nearer zero, and zero when the two lie on either side of it (ADR-0048). It also
  raises N-19 when the hosted Work Pack refuses it for its clock, five minutes either way (ADR-0098).
- A team PC that synced before the loss proposes the take-over from its own clock: `keep` is the
  lost PC's last event written before the time the person gives for the loss that this PC first
  held before it, and the PCs to remove are the lost PC and every PC but the successor's that this
  PC first saw listed at or after the loss. A PC records when it first saw each device listed. The
  person confirms both on the successor's PC, whose software takes over from the sequencer of its
  own view, which a thief may have moved to a puppet. A take-over the fold would not accept is
  refused, not written, and so is one whose kept state the successor's PC holds no key for or
  that leaves the last key epoch (ADR-0048). The successor's PC judges both on the fold that
  includes the take-over. It seals the take-over under a key from its vault, from the grant in
  its own slot or from the recovery grant, and only when the rotation that this fold leaves in
  force commits to that key (ADR-0053).
- A PC keeps a granted key only when it is its epoch's key: the tender's creation opens with it,
  for epoch 1, and the rotation the fold counts commits to it, for a later epoch. A rotation's
  payload carries that commitment. The successor's recovery keeps keys by the same rule
  (ADR-0048). A PC keeps the key that it holds. A held key that the counted rotation does not
  commit to is replaced only when a take-over cut the rotation that the held key came from.
  While two rotations of the sequencer name one epoch on a fork that no take-over cut, a PC with
  no key of that epoch keeps none (`EPOCH_CONTESTED`, ADR-0053).
- The Authority's PC grants every slot of every key that it holds. Any other PC grants a later
  key to the Authority's PC's own slot only (ADR-0053).
- A rotation's software takes the first epoch above the tender's that no held event, no key grant
  in the folder and no key in the PC's vault uses, and makes a fresh key for it.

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
- A tender whose creator's PC is gone, or whose creator held the sequencer role, is deleted
  after retention only with the recovery key.
- A take-over that cuts back removes every device that held the role after `keep`, even one the
  thief handed the role to that wrote honest work after `keep`.
- Removal is per tender: a tender nobody rotates keeps accepting a stolen non-sequencer PC's
  events.
- After a thief handed the role to a PC that it listed, a take-over from that PC that keeps an
  event of the other branch of the fork is refused. The successor keeps the event before the
  fork (ADR-0053).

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
   refuses any other. There is no separate body schema version. `open` also refuses a kind of event or a field
   that this build does not know, with the same error
   ([ADR-0096](../adr/ADR-0096-an-event-of-a-newer-version-asks-for-an-update-and-raises-no-alarm.md)).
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
    Since [ADR-0091](../adr/ADR-0091-a-new-recovery-kit-vouches-for-what-the-earlier-ones-attested.md), a
    pull opens a held take-over or deletion again while it counts as unattested.
36. **`open` asks `Offices::attested` for the kit's word on an event**, a trait method whose default
    is `None`; only `VerifiedDirectory` answers. A bare list of devices attests nothing. In
    production only `open` gives another PC's event an attestation.
37. **`RecordedEvent::attested: bool` is `attestation: Option<Attestation>`** (a 64-byte value in
    `kotev-domain::ids`; `attested()` reads it), so the ceremony PC keeps the signature and seals
    it at push. One event has one attestation, so merging copies keeps the one that has it.
    Migration 0010 rewrites T-01 for `$.attestation`; events stored with the old flag read as
    unattested.
38. **The recovery key changes only when the current kit attests the change** (adds to 29).
    `adopt`, enrolling again and a confirmed re-pin refuse a directory whose recovery key
    differs from the pinned one unless `recovery_change`, after `earlier_recovery_changes`, carries each kit's signature
    over the organisation, the previous key and the new key (`RECOVERY_KEY_CHANGED`). Without
    that rule a stolen Authority PC could sign a directory listing a kit of its own and attest
    its own take-over. Two holders of the current kit change the kit on the Authority PC, and the
    new kit counts only once two of its own shares are typed back (ADR-0085). The
    Authority then rewrites every held epoch's recovery grant to the new slot, at each sync until
    no tender is left. Later
    directories keep the change, so a PC that missed the change serial can still adopt. The attestation of an earlier kit
    counts only for the events of `earlier_attested`, which the new kit signs as it takes over (ADR-0091).
39. **The ceremony.** `WorkPackService::execute_attested`; `WorkPackSync::take_over_removing` and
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

Succession after the unit 2b review (by the succession delegate, 2026-11-28; none yet accepted by
the lead). Findings F2, F3 and F9 of `../../review-2b/findings.md`. Model, generators, attack runs,
red and green runs, the differential and deep property runs and the mutation checks:
`../../succession/`. Each entry names the earlier entry it changes.

49. **`keep` may name any spine event of the take-over's own past (finding F2; changes 6).** A thief
    holding the sequencer could hand it to a puppet Authority device it listed, so `from` had to
    be the puppet and `keep` an event of the puppet, and the thief's acts after the loss stayed.
    Now `keep` is none, an event of `from` or a spine event, in the take-over's past. A `keep`
    before `from`'s tenure cuts the spine back to it: every spine event after it goes, the
    removals made there are undone, and every device that held the sequencer role after it,
    `from` included, is removed. Each keeps every batch up to `keep`, not only `keep`'s past: a
    take-over that beat a hand-over can be followed by one that rests on that hand-over, so a
    batch on the spine need not be in `keep`'s past (`f2_a_cut_back_keeps_every_batch_up_to_keep`).
    The devices it removes are the holder right after `keep`, each holder on the spine since, and
    each device an earlier take-over removed since, so a device one cut back removed stays removed
    after a later one (`f2_a_device_one_cut_back_removed_stays_removed_after_a_later_cut_back`).
    Entry 6's reason, a later take-over cutting the take-over it relied on and leaving a removed
    event on the spine, does not arise: the walk goes back to `keep` and takes the new take-over
    from there, so nothing after `keep` stays on the spine. `spine_cut` lists every spine event cut.
50. **A take-over belongs to `from`'s tenure in its own past (found while porting F2).** The walk
    checks take-overs at the start of each tenure, so one from a device that held the role twice
    matched its first tenure: a thief that hands to a puppet and takes the role back kept the
    puppet, whose documents still counted. A take-over is now not valid in a tenure whose start
    lies before the start of `from`'s tenure in the take-over's own past
    (`f2_a_take_over_belongs_to_the_tenure_of_from_in_its_own_past`). The non-causal case of
    entry 21 is unchanged: there the tenure's start is not in the take-over's past at all.
51. **A removal the take-over cuts does not count against its writer (finding F3; changes 19
    and 22).** The thief, still the sequencer, rotated the successor's device out; the
    successor's honest draft had that rotation in its past, so its take-over was invalid, and the
    thief could repeat it for every new PC. Now a rotation or take-over on the spine after the
    point the take-over cuts to (`keep` on the spine of its past, else the start of `from`'s
    tenure there) does not count against the writer, in the take-over's own past or in the walk.
    The alternative, a draft that leaves the cut events out of the take-over's past, was not
    taken: the fold would still judge by the take-over's past, so a thief rotation an honest
    member's event built on could not be left out, and the rule would sit in each PC's software
    instead of in the fold every PC runs. With this rule it is not needed. `Fold::draft` lets a
    removed device draft a take-over, since only the fold can tell whether the take-over cuts the
    removal. N6 (entry 19) now ends with the successor as the sequencer
    (`n6_a_take_over_counts_though_a_rotation_after_keep_removed_its_writer_and_cuts_that_rotation`).
52. **The sequencer re-anchors with a take-over from itself (finding F9; changes 6 and 43).** A
    sequencer restored from a backup whose last own event was lost everywhere could never write
    again. A take-over whose writer is `from` is now valid: the writer stays the sequencer and is
    not removed; its events outside what the take-over keeps that do not have the take-over in
    their past are `Removed`, so a copy of the lost event that turns up later changes nothing. The
    writer of a take-over that cuts back, if it held the role after `keep`, re-anchors the same
    way instead of being removed; otherwise a thief that hands the role to the successor's own
    device after the theft would leave no valid cut back
    (`f2_a_thief_that_hands_the_role_to_the_successor_still_loses_what_it_wrote_after_keep`).
53. **A take-over cuts back only across take-overs it saw (found by the property run).** Two
    re-anchors of one sequencer from one spine tip each cut the other back for ever: the walk
    did not end. Two concurrent take-overs already have a winner, the smaller name, so a
    take-over that would cut back across an accepted take-over not in its own past is not valid
    (`f9_two_re_anchors_from_one_spine_tip_the_smaller_name_wins_and_the_walk_ends`). This is the
    brief's reading: a take-over may cut back across an earlier take-over it saw. The walk then
    ends: each accepted take-over removes or re-anchors every device that held the role after its
    cut point, a removed take-over never counts again, a removal by a take-over is never undone by
    a later cut back, and a cut back across an accepted take-over needs it in its past.
54. **A re-anchor rests on its own tenure (found by the differential run).** A take-over from
    itself whose past reaches the role by another path, without the spine event that began the
    sequencer's tenure, made the spine non-causal; a later take-over that removed that sequencer
    kept only the re-anchor's past and left the tenure's earlier start removed on the spine. A
    re-anchor within the tenure is now valid only with that spine event in its past
    (`f9_a_re_anchor_without_its_tenures_start_in_its_past_is_not_valid`); an honest re-anchor
    names the spine tip, so it always has it.
55. **How the walk goes back.** The walk keeps the sequencer after each spine event and a log of
    removals and accepted changes, with the log's length when each spine event was pushed, and
    goes back to a spine event by undoing the log past it. While it follows `from`'s chain up to a
    take-over, `from`'s removal is pending and not yet logged, so going back to an event of that
    chain does not keep the take-over's removal. Cost: one bit set of the batches up to `keep`
    per cut back, and the take-over checks read the log; an honest tender with no take-over pays
    one log length per spine event.
56. **Sealing and drafting a take-over (found while porting F3).** The successor drafted under the
    key epoch of the thief's rotation it cuts, and the thief had made no key for it, so the
    take-over could not be sealed. A take-over is sealed under the key epoch of the state it
    leaves: the fold keeps the epoch after each spine event's batch. A removed device's take-over
    names its own last event as `own_prev`, removed or not, so its history does not fork when the
    take-over brings that event back
    (`f3_a_removed_devices_take_over_names_its_own_last_event_and_does_not_fork_its_history`).
    Its `order` drops the
    events of every sequencer it removes and opens the batches of the spine events it cuts. Limit
    kept: a device a cut rotation had removed comes back, and its events after that rotation are
    not in the successor's `order`, so the fold reports `order_invalid` and uses the fallback
    order; it changes no membership.
57. **The service (changes 39 and 43).** `execute_attested` refuses, with `NotSequencer`, a
    take-over the fold of everything held would not accept, so the ceremony never writes one that
    changes nothing (the review's F12 closes with it). A take-over from this PC itself skips the
    `OwnHistoryBehind` guard, which is what it is for, and clears the own-history record, so the
    next listing starts it again. `WorkPackService::reanchor` and `WorkPackSync::reanchor` write
    it with `keep` the spine tip this PC holds. `continue_without_own_event` still refuses the
    sequencer; the shell offers the re-anchor instead. The caller of
    `WorkPackSync::take_over_removing` names as `from` the sequencer of its own view;
    `proposed_keep` is unchanged.
58. **A hand-over to an Authority entry listed inactive is still accepted.** Considered as a
    second line for F2 and not taken: entry status may change between directory serials and PCs
    hold different serials, so `open` reading it would make the fold depend on the directory a PC
    holds, not on the events, and break convergence; and the thief can list the puppet active.
59. **What the desktop still needs (not changed here; another delegate is editing it).**
    `App::take_over` should take over from the sequencer of the PC's own view, with `keep` from
    `proposed_keep` for the lost PC; the review's `review_2b_a_take_over` test does the old two
    take-overs and should be ported to the one. `App` needs a re-anchor command (two shares, then
    `WorkPackSync::reanchor` and a push) that the shell offers when `continue_without_own_event`
    refuses the sequencer; `review_2b_a_restored_sequencer` can then be ported to the desktop.

Review of ADR-0041 (by the WE delegate, 2026-12-04; none yet accepted by the lead). Findings:
`../../review-41/findings.md`. Model, attack runs, red and green runs, cost runs, the
differential and deep property runs and the mutation checks: `../../we/`. ADR-0044. Each entry
names the earlier entry it changes.

60. **Only the creator's device confirms a retention shred (finding S1; changes section 9 and
    entries 32 and 41).** A thief holding the stolen Authority PC signs directories, so it can list
    a puppet under any key: a new key, or a key the creation names, listed inactive beside its
    honest device (`directory::check` refuses only two active entries for one key, and `open` does
    not read the status, entry 58). No key or office rule tells a puppet from a member, and the
    confirmation's own past, which the thief writes, cannot either. The creation is fixed before the
    loss and names one device the thief cannot add: its writer. A retention confirmation now counts
    only from the device that wrote the creation, with another key than the request's, written at or
    after `retention_until`, not removed by the spine of its own past, and only when that device
    never held the sequencer role on the spine of the request's own past (the stolen PC may have
    written the creation and handed the role on). The rule reads only the pasts of the request and
    the confirmation, so the shred stays monotone. It also closes the attack before the take-over:
    in the model a puppet's confirmation of the thief's zero-day close shredded 197 of 197 histories
    in the window and 189 of 189 after the take-over without the rule (switch `creator_confirms`),
    and none with it. `WorkPackService::confirm_retention_shred` refuses `NotAllowed` on any other
    PC; `App::sync` already passes domain errors by. Cost: deletion after retention needs the
    creator's PC. A tender whose creator's PC is gone, or whose creator held the sequencer role, is
    deleted only with the early-deletion ceremony.
61. **A take-over names further devices to remove (finding P1; changes 6 and 49).** `TakeOver {
    from, keep, removed }`. Each device in `removed` other than the writer leaves with the same cut:
    within `from`'s tenure it keeps what `from` keeps; cutting back it keeps every batch up to
    `keep`, as the holders after `keep` do, and stays removed after a later cut back. `removed` is
    left out of the payload when empty, so earlier take-overs keep their bytes and names.
    `WorkPackService::proposed_removals` proposes the lost PC and every other PC but this one whose
    first event in the Work Pack was written at or after the loss; the person confirms the list and
    adds any directory entry listed after the loss. A puppet that wrote nothing before the take-over
    leaves with the successor's rotation, and its confirmations never count (60). The honest
    take-over's `order` leaves their events out as it does `from`'s.
    `WorkPackSync::take_over_removing` writes it, and `App::take_over` passes the list the person
    confirmed from `App::proposed_removals` (ADR-0047). Model (switch `named`): a puppet member's
    document after the loss stood in 74 of 193 histories without the rule, none with it.
62. **Finding H1, admitted.** A cut back still removes every device that held the role after `keep`,
    so a thief that hands the role to another Authority device makes the take-over remove it, with
    what it wrote after `keep` (model: 121 of 133 histories, every switch on). Removing only the
    named devices (61) would close it, but a successor that failed to name a puppet Authority would
    then keep the puppet's documents. Low: the directory lists one
    active Authority, so any other Authority entry is a retired PC or the successor's own device,
    which re-anchors instead (52). Pinned by
    `h1_admitted_a_cut_back_removes_an_authority_device_the_thief_handed_the_role_to`.
63. **No key epoch is used twice (finding K1 and the suspected K2; changes 51 and 56).** In the fold
    a rotation names an epoch above the tender's, and is refused `WrongKeyEpoch` when a rotation in
    its own past, removed or refused, named the same epoch; it may skip epochs. `Fold::draft`
    refuses an epoch a held rotation names, and `Fold::next_epoch` gives the first free one.
    `WorkPackSync::rotate_key` takes the first epoch above the tender's that no held event (its key
    epoch or the epoch it names, removed ones included), no key grant or recovery grant in the
    folder and no key in this PC's vault uses. `execute_with_key` is deleted: a rotation stores only
    the key it made, for an epoch nobody has a key for, so `put_once` finds fresh slots and
    `take_key_grants` holds no older key for that epoch. A cut rotation's epoch, an epoch only
    grants name (K2: grants pushed, event lost; the K1 variant: the thief's grants refused after a
    re-pin still fill their slots) and the epoch of a key `recover_keys` took are all skipped.
    `rotation::rotate` takes the epoch from its caller. Model (switch `fresh_epoch`): the
    successor's rotation named the cut rotation's epoch in 197 of 197 histories without the rule,
    none with it. Limit: whoever can write to the folder can make the next rotation skip epochs, one
    grant file per epoch.
64. **The report's walks (finding C1; changes 28 and 55).** `succession_conflict` no longer lists a
    change an accepted change has in its past: that change's writer saw it, so it is not concurrent,
    and `spine_cut` lists it when it was cut (entry 21's reading). In entry 21's example A4's
    take-over is now reported only by its `NotSequencer` refusal. With no attested take-over held
    and no fork on the spine the loop is skipped: a change's own past then walks the whole spine up
    to the last spine event it holds and stops, so it accepts nothing the whole set does not. The
    model keeps the full loop, so the differential checks the shortcut. The other walks of the loop
    are not cached. `successors` searches a device's own chain, when its events are one chain of
    Authority acts and it never re-anchored, by binary search for the first event with `x` in its
    past: what a scope holds and a removal keeps are pasts, so what is alive on the chain is a
    prefix. A forked or re-anchored device keeps the scan. `link_visits` now counts the events the
    walks examine, so invariant 9 sees walk work. Cost: release, one fold per process, base a2dcbac
    and the fix interleaved, five runs each, load 10 to 13 on four cores from other work. The
    review's ping-pong of 1,001 hand-overs with the F2 take-over: 20.2 s (15.4 to 30.1) and 60 MB
    before, 0.029 s (0.013 to 0.040) and 3.6 MB after; 1,000 hand-overs taken over from the thief:
    19.5 s before, 0.034 s after; the off-spine flood of 1,000 hand-overs with no take-over: 109 s
    (45 to 151) and 101 MB before, 0.013 s (0.008 to 0.060) and 6 MB after. Spine, removed events
    and sequencer are the same on both sides. `link_visits` is 22,042 against the bound 257,024 on
    the first; before the shortcut the flood counted 10,028,006 against 512,512, which invariant 9
    now sees. Limit kept from entry 28: with an attested take-over held, each change of sequencer no
    accepted change saw still costs one walk, so a removed thief's hand-overs written without the
    take-over cost one walk each.
65. **Two report defects after a re-anchor (found by the desktop owner porting entry 52).**
    `spine_cut` listed the re-anchor and every later spine event, which all count, so each later
    sequencer write raised N-17 on every other PC; it now lists neither a take-over nor an event
    built on it. When the lost event turned up, `forked` reported the sequencer, though the
    re-anchor does not fork its history; `forked` now reads only events that are not removed.
    Neither changes a verdict.
66. **The review's other suspected items, judged by reading, not run.** The fallback order a puppet
    could grind applies only to a take-over's batch that brings back a device a cut rotation removed
    (the shortcut in 56), and a puppet the take-over names (61) has no event in that batch. Not
    changed. A thief that forks its chain before `keep` and holds the fork with puppets moves `keep`
    off the spine; a take-over from a puppet keeping it is then refused `NotSequencer` before
    anything is written, and the person keeps an earlier spine event. The stolen PC's acts between
    the two are lost, and members' events stay. Admitted; the runbook says what to do.

Review of ADR-0042 to ADR-0045 (by the WI delegate, 2026-12-04; none yet accepted by the lead).
Findings: `../../review-44/findings.md`. Models, attack runs, red and green runs, cost runs, the
differential and deep property runs and the mutation checks: `../../wi/`. ADR-0048. Each entry
names the earlier entry it changes.

67. **A granted key is kept only when the counted rotation commits to it (finding K3; changes 63).**
    In the window before the team re-pins, the stolen PC is the Authority in every member's
    directory, so `grant::may_grant` lets it grant any epoch. It granted each member a key of its
    own for epoch 2 with no rotation and deleted the grant files; the successor's rotation then
    named epoch 2 with a fresh key that no member took, since `take_key_grants` never replaced a
    held epoch. A rotation's payload now carries `key_commitment`, SHA-256 over
    `Framed("KotevIQ/key-commitment/v1", [epoch, key])`, set by `WorkPackService::rotate` from the
    key `WorkPackSync::rotate_key` made. `Fold::key_commitment(epoch)` gives the commitment of the
    applied rotation naming the epoch. A PC keeps a granted key of an epoch above 1 only when that
    commitment matches, replaces a held key that does not (entry 80 narrowed this to a key whose
    rotation a take-over cut), and leaves in the folder a grant of an
    epoch no counted rotation names (it is still checked: a grant a device may not give is set
    aside as before). A grant whose key does not match is refused `KEY_NOT_COMMITTED` and set
    aside, so the Authority's PC grants the slot again. A rotation is sealed under the epoch it
    leaves, so a pull that brings a rotation takes its key in a second pass and opens the new
    epoch's events then; what a pass does not take is reported as the last pass left it. The
    commitment is in the payload, left out when absent, not in the body: the desktop's tests build
    `KeyEpochRotated` field by field. The fold judges nothing by it. Model (`keys.py`, switch
    `commit`, 400 seeds): the thief's key kept for the successor's epoch in 35 of 400 histories on
    the folder with the rule off, none with it on; on the hosted Work Pack 0 either way, since the
    thief cannot delete its grants there and the successor's rotation skips their epoch.
68. **The creation commits to the first key (ADR-0046's open case).** The creating PC could seal a
    key of its own making to a PC in its creating push, and the PC kept it. The creation's payload
    now carries `key_commitment` of the first key, so the creation's content hash, its name and the
    Work Pack's ID depend on it, and every copy of the creation commits to the one first key: its
    writer can seal a second copy under another key (the name hashes the plaintext, and the AEAD is
    not key-committing), but that copy still commits to the real key. A PC keeps a granted first
    key only when the creation opens with it and commits to it. The PC reads the creation by the
    name that a first-key grant's creation proof gives, or else finds it among the listed events
    by its clear fields (`envelope::claimed_creator`) and skips each file it cannot read
    (ADR-0051). A copy that opens and commits to another key refuses the key (`KEY_NOT_COMMITTED`,
    set aside). A copy that does not open
    refuses the grant only when the creation's own writer signed it, since no other device can
    seal the creation; any other grant waits (`CREATION_DOES_NOT_OPEN`) and is never set aside, so
    no decryption failure on a folder file sets aside an honest grant. Every PC that holds the
    creation and the first key puts the creation back when the stored copy does not open with that
    key (`keep_creation`). Until ADR-0053 only the Authority's PC did, and that PC may be the
    stolen one. The commitment hides the key: it is a hash of 32 uniformly random bytes, so
    no nonce is needed, and the creation's salt already makes each Work Pack's ID unique. A first
    version that only checked that the creation opens was replaced after review: it bound nothing.
    Cost: the desktop's tests pin the scripted tender's ID and its fixtures, which change. Model
    (`keys.py`, rules `off`, `opens`, `commits`, 400 seeds, with the creator's copy swapped in at
    random): a PC kept a first key of the creator's making in 355, 80 and 0 histories, and with
    `commits` no PC was left without the real key.
69. **The successor's recovery takes the same rules (K3).** `WorkPackSync::recover_keys` keeps a
    first key only by entry 68's rule and a later one only when the counted rotation of the events
    it holds commits to it. It pulls after each round of keys it took and goes on while a pull
    brings a rotation whose key it can take, so a tender several epochs in is recovered in one
    call. A recovery grant of an epoch nothing commits to is listed in `refused` with
    `NO_COMMITMENT_YET` and its key is not kept; the next rotation still skips its epoch because the
    grant is listed.
70. **A team PC proposes the take-over from its own clock (findings B1, B3, P2; changes 39, 57, 61).**
    `proposed_keep` and `proposed_removals` read `written_at`, which the thief sets: a back-dated
    withdrawal (B1), a back-dated zero-day withdrawal with a retention request (B3) and a
    back-dated rotation to `u32::MAX` (B2) were proposed as the event to keep, and an honest PC
    whose first event came after the loss was proposed for removal (P2).
    `WorkPackSync::take_over_proposal(workpack_id, lost, lost_at, successor)` runs on a team PC that
    synced before the loss. It pulls first, so it answers from the newest listing. `keep`
    (`WorkPackService::keep_held_before`) is the lost PC's last event written before `lost_at` that
    this PC first held before it, `ProposedKeep::Nothing` when there is none, and
    `ProposedKeep::Unknown` when this PC held nothing of the Work Pack before the loss. `removed`
    is the lost PC. `review` is every PC but `successor` that this PC first saw listed in a
    directory it enrolled with or adopted at or after `lost_at`, by its own clock then
    (`PinStore::first_listed`, table `device_listed`, migration 0012, every adopted serial
    included). A PC listed between this PC's last sync and the loss is honest and also first seen
    after the loss, so `review` is for the person to confirm, not removed by default. A PC that did
    not see the lost PC listed before the loss is refused `NOT_SYNCED_BEFORE_THE_LOSS`. A
    countersigned proposal was not taken: it needs a new object kind the hosted Work Pack does not
    store. `proposed_keep` and `proposed_removals` are deleted, and the desktop takes the proposal from a team PC with `App::take_over_proposal` (ADR-0049). Two
    first versions were replaced after review: one recorded listing times per Work Pack at pull
    time, which named an honest PC listed long before the loss in a Work Pack first pulled after
    it, and neither pulled first. Model (`proposals.py`, switch `held`, 400 seeds): a thief's event
    kept in 147, an honest PC proposed in 268 and a puppet missed in 66 with the rule off; none of
    the three with it on. Cost: `keep` is the last event the team PC held before the loss (older
    than the lost PC's last in 172 of the model's sparse-pull histories), and a PC that pulled
    nothing before the loss cannot propose (92).
71. **The successor refuses a state it cannot seal or rotate on (finding B2).**
    `WorkPackSync::take_over_removing` refuses `TAKE_OVER_UNSEALABLE`, writing nothing, when the
    take-over's key epoch (`Fold::take_over_epoch`, the epoch of the state it keeps) is one this PC
    holds no key for, or `u32::MAX`, after which no rotation can follow.
72. **B3 needs no new confirmation rule.** With the proposal from a team PC, the thief's back-dated
    request is cut. A request the person keeps anyway is still confirmed only by entry 60's rule:
    the creator's PC, counting the organisation's retention from when it first held the close.
73. **Successors of a forked or re-rooted chain are found by search (finding C1; changes 64).**
    `own_chains` splits every all-Authority device's `own_prev` forest into chains (a root, or an
    event whose previous one has another first next event, down each first next event).
    `successors` binary-searches each chain for its first event with `x` in its past and keeps it
    when its previous event lacks `x`; alive is a prefix of each chain unless the device
    re-anchored, which keeps the scan.
74. **The succession report is capped in an order no writer chooses (finding C1, and the review of
    the first cap).** One fork on the spine and a second root per device re-enabled the report:
    1,005 events took about 8 s, 125,884,767 link visits against the bound 257,280. The report now
    checks attested take-overs first and always, then the changes of devices the spine did not
    remove, then the rest, each class in causal order. Once the walks of the last two classes reach
    half the invariant 9 bound (`2 * 64 * events`), counted apart from the fold's own work, the
    changes left are listed in `Reports::succession_unchecked`; `new_since` raises the list again
    when new names join it. The fold is a function of the set, so every PC holding the same events
    computes the same cut. A first cap that counted the fold's work and checked in causal order let
    a removed thief's flood before a concurrent take-over keep that take-over out of the report
    (model `report_cap.py`; Rust
    `a_flood_of_hand_overs_before_a_concurrent_take_over_cannot_keep_it_out_of_the_report`, red on
    that cap). The incremental walk was not taken: each change's own past is a different scope.
75. **A directory's bytes are right when they are a directory of the named serial under the
    pinned key (findings D1, D2; changes ADR-0042's put-back).** Serial 1's bytes under serial 2's
    name verified under the pinned key, so no PC put serial 2 back (D2): they are now set aside.
    Any bytes that are not a directory of the named serial under the pinned key are set aside and
    the PC's own directory put back, a directory under another key included. Two first versions
    were replaced after review. One took a directory under a key the PC re-pinned away from as
    right: after a theft that key is the thief's. The other left a directory under the key its own
    bytes carry when the folder showed it had been set aside before: that trusts a stranger's key,
    and the folder's set-aside files are the attacker's to plant or delete. D1 is admitted until
    the last PC re-pins: a re-pinned PC and one not yet re-pinned cannot tell each other's key from
    a stranger's, so they exchange the directory on each sync until both have re-pinned, with at
    most two set-aside files (76). Pinned by
    `r44_d1_two_honest_pcs_pinned_to_two_authority_keys_stop_undoing_each_other_once_both_re_pin`.
76. **Set-aside files are named by their slot and their bytes.** `.set-aside.<file name>.<SHA-256 of
    the bytes>`: the same bytes set aside again, by this PC or another, leave one file, and the
    process-and-counter name two PCs could share is gone. The file name says which copies go when a
    recovery grant is destroyed (ADR-0085).
77. **N-19 needs more than half of the devices (finding N1; changes 44).** For an even count the
    median is the middle value nearer zero, and zero when the two lie on either side of it, not
    their mean. One colleague who wrote offline and uploaded hours late no longer raises it.
78. **Finding N2, admitted.** From arrival times alone, a clock hours ahead on a tender whose
    writers write further apart than that is F5's right clock on a PC that was away, which must
    not raise N-19. It is raised once the others write closer together than the clock is off.
    Pinned by `n2_admitted_a_clock_hours_ahead_on_a_tender_whose_writers_write_further_apart_raises_no_n_19`.
79. **The review's other suspected items.** `App::take_over` now names the PCs to remove
    (ADR-0047). The macOS key store ignoring the data folder and junk Work Pack folders folded on
    every sync are in the desktop, which another owner edits; not changed. K3 by a race on a transport that cannot delete: the
    members refuse the thief's key by entry 67; on the hosted Work Pack the successor cannot grant
    before the operator names it in the registry and the thief cannot after, so the race has no
    window there. The set-aside name collision is entry 76.
80. **A take-over settles a contested key epoch (ADR-0053; changes 67 and 68).** The fold did not
    change. A thief with the stolen Authority PC wrote a second rotation for epoch 2 on a fork of
    the spine, under a smaller name, and swapped the epoch's recovery grant. The successor's PC
    opens no event of epoch 2, so its fold picked the thief's branch and `recover_keys` kept the
    thief's key. `contested_epochs` in `crates/kotev-sync/src/round.rs` now reads the fold: on a
    fork (`Reports::anchor_forked`), two rotations of one epoch that the sequencer of each branch
    wrote make the epoch contested. A PC with no key of it keeps none (`EPOCH_CONTESTED`) and
    reads the listed events with the granted key in memory. `WorkPackService::take_over` folds
    with the drafted take-over and seals it under the epoch of that fold's tender. The successor's
    PC keeps a key from its own slot or the recovery slot only when the rotation left in force
    commits to it, else `TAKE_OVER_UNSEALABLE` and nothing is written. A held key is replaced only
    when a take-over cut its rotation (`Reports::spine_cut`). A PC that is not the Authority's
    grants a later key to the Authority's PC's slot, `grant_again` covers every epoch a held
    rotation names, and every holder puts the creation back. Left open: after a hand-over to a PC
    the thief listed, the fold refuses the take-over that keeps an event of the other branch.
    Pinned by `r53_probe_after_a_hand_over_to_the_thiefs_second_pc_the_new_pc_keeps_no_key_of_the_thiefs`.
    Also open: after a take-over that keeps the event before the fork, the successor's fold leaves
    waiting each event built on one that a team PC sealed under the cut epoch before it pulled the
    take-over. Pinned by
    `r53_limit_what_a_team_pc_seals_under_a_cut_epoch_before_it_pulls_the_take_over_waits_on_the_new_pc`.
