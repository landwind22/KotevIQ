---
status: accepted
date: 2026-11-27
decision-makers: repository owner, delegated to the engineering lead
---

# Harden the event fold against a modified client

## Context and Problem Statement

Five to seven PCs write to one tender offline and sync through a host that holds only
ciphertext ([ADR-0004](ADR-0004-tender-state-is-a-fold-of-its-events.md),
[ADR-0013](ADR-0013-key-hierarchy-and-key-delivery.md)). The specification names the stolen
laptop and the departing key holder as threats the product must control. Both hold a tender
key and a device key, so both can sign and seal any event they like with a client of their own.

An independent adversarial review ran such a client against the fold and the sync round. Each
finding was a running test.

1. A key holder wrote one event with the largest clock value. It was refused, and it still
   became a head and set the fold's clock. Every later event from every PC stayed pending. The
   tender was frozen on every PC.
2. A department lead wrote a second `TenderCreated`, dated before the real one, that named
   itself owner of every section. Every PC applied it and refused the real one.
3. A removed Authority PC dated a withdrawal and a shred just before the rotation that removed
   it. Every PC applied them and destroyed its keys.
4. A removed PC dated an event before its own earlier events. ADR-0013 said that could not
   happen.
5. A department lead withdrew another department's pass/fail requirement. The gate opened.
6. A department lead put a key of its own making into another PC's first key slot. That PC
   accepted it without complaint and could not read the tender.
7. After a shred the keys were gone, and the store still folded the whole tender from the
   plain events it kept. Decrypted section drafts sat in plain files.

Three more gaps came out of the same reading. A zone name parsed against the operating
system's zone database, so two PCs could judge one event differently. Nothing capped the device
directory the Authority signs, so the key limit of the licence package was not enforced where
tender keys are handed out. And a clock value that was merely large, on an event the rules
allow, could be applied.

Which rules make the fold, the key grants and the local store hold against a client that signs
whatever it likes?

## Considered Options

For where a removed PC stops writing:

- A point in clock order: events that sort after the rotation are refused (ADR-0013).
- A cut-off the Authority declares: a sequence number per device, pinned to the events the
  rotation was written after.

For who may create a Work Pack and grant its first key:

- Any active device, because any key holder may create a tender (ADR-0013).
- The device the Work Pack ID is derived from.

For what a shred removes from a PC:

- The content keys only (ADR-0013).
- The keys, the events, the read models and the section files, leaving a tombstone.

## Decision Outcome

Chosen: a sequence cut-off pinned to what the rotation saw, a Work Pack ID derived from its
creator, and a purge on shred. The rules are lettered. The letter that starts a test's name is
the rule the test pins.

**A. A sequence number for each device.** `EventMeta` has `seq`, the author device's count of
its own events in the Work Pack, from 1. It is signed in the envelope and bound as associated
data like the other clear fields. In `Fold::of` a device's events apply only in sequence. The
next number is settled. A higher one waits as pending. A lower or repeated one is refused with
`SequenceReused`. Of two events with one device and number, the one another PC has built on
keeps the number. "Built on" means that an event signed by a different PC names it as a
parent, directly or through its parents. Its author cannot make that true afterwards. Where
none or several have been built on, the first in the fold's order takes the number.

**B. Removal is a cut-off, not a point in clock order.** `KeyEpochRotated` carries `cut_offs`:
for each removed device, the last `seq` the Authority accepts, which is the highest its PC
has settled when it rotates. `Fold::of` reads every rotation before it applies any event,
because a back-dated event sorts before the rotation that removes it. From a removed device
only the events its removal had seen apply: those numbered up to the cut-off that the
rotation names, directly or through its parents, as events it was written after. Every other
event of that device is refused with `NotAllowed`, whatever clock value it carries. The
cut-offs are settled outward from the PC the Authority key is on now, which the roster marks
as active:

1. A cut-off declared by the active Authority's PC counts without condition.
2. A PC that held the Authority key earlier and was itself cut off in a step before: its
   rotations count when its own removal admits them, and no others.
3. A cut-off, once settled, is not changed by a PC settled in a later step. Within one step
   the lowest number declared for a device wins. The active Authority's PC is never cut off.
4. An earlier Authority PC that nothing has cut off still counts in full.

So a lost Authority PC's rotations from before it was lost stay valid in a replay, and what a
thief rotates with it after the successor's rotation does not. The rule is stated once, on
`cut_offs` in `kotev_domain::state`.

**C. One creation event, bound to its creator.** `TenderCreated` carries a random nonce. The
Work Pack ID is a UUIDv7-shaped value: its timestamp is the creation time, and its other 74
bits are the start of a SHA-256 over a tagged, framed encoding of the creating device ID, the
nonce and that timestamp (`kotev_crypto::creation`). `envelope::open` refuses a `TenderCreated`
unless the Work Pack ID is the one its signing device derives from the body's nonce.
`envelope::seal` and `WorkPackSync::open_work_pack` refuse the same thing earlier. The creator's
grant of the first key carries the nonce in its signed fields, and `grant::may_grant` accepts
the key of epoch 1 only from the device the Work Pack ID is derived from, or from the
Authority's device. The Authority's device is allowed because it passes the earlier keys to a
PC it adds later (UC-16), when the creator's PC may be gone. Later epochs stay with the
Authority alone. The fold still applies only the first `TenderCreated` it meets.

**D. A clock value cannot poison the stream.**

- A refused event does not move the fold's clock and is not a head. It still counts as
  settled, so events that name it are not held up. A pending event does not move the clock
  either.
- `Hlc::tick` and `Hlc::merge` fail with `ClockExhausted` at the largest value. They no longer
  return a value that sorts at or below what exists.
- `WorkPackService::receive` does not store an event whose clock value is more than ten minutes
  ahead of this PC's clock (`MAX_CLOCK_AHEAD_MS`). It reports the event as held, and a later
  pull takes it. This check reads the local clock, so it stands at the boundary and not in the
  fold. The fold stays a pure function of the stored events.

**E. Who may change the requirement list.** `RequirementsExtracted` may supersede or withdraw
a requirement only when the Bid Manager or the Authority writes it, and only for an addendum
document (`AddendumRequired`). Any key holder still adds a document and extracts new
requirements (FR-01).

**F. Shredding removes the tender from the PC.** When the committed fold is shredded and none
of the Work Pack's events waits in the outbox, the same store transaction deletes the Work
Pack's events, outbox rows, read models, content keys and section files, and writes a tombstone
of the Work Pack ID, the tender ID and the shred time (`kotev_store::shred`). The PC that
writes the shred keeps the tender until the shred event is uploaded, because that event is
sealed under the tender's key. A tombstoned Work Pack takes no event, key or file again.
Section versions, sealed and decrypted, are kept in the `section_file` table of the encrypted
store, behind the `SectionFiles` port. The plain-file implementation is deleted.

**G. One time-zone database on every PC.** The workspace builds `jiff` with its default
features off and `tzdb-bundle-always` on. A zone name parses, and a date is computed, from the
bundled database only. The desktop crate enables `tz-system` to ask the operating system which
zone the key holder is in.

**H. The directory respects the licence.** `directory::sign` takes the organisation's licence
package and refuses a list with more active devices than the package has keys (`OVER_PACKAGE`,
rule C-01). Each active device is one key, because no key has two active devices (C-02). A
directory does not name its package, so `directory::verify` holds every directory to the
largest package.

### What this supersedes

- ADR-0013 said a removed PC can write an event with a clock value before the rotation, as
  long as it is later than the PC's own last event. That limit is closed by rule B.
- ADR-0013 said the key of epoch 1 may come from any active device, and listed as a limit that
  a member could fill another device's first slot. Rule C replaces that rule. A slot filled by
  anyone but the creator or the Authority is refused and reported.
- ADR-0013 said the decrypted section files a PC keeps are the shell's to delete, and that a
  shredded tender's events stay in the store. Both statements are corrected by rule F.
- ADR-0004 said an event waits until its parents have arrived and listed the sort order as the
  whole of the ordering. The order is unchanged. Rules A, B and D add what the order alone
  could not give.
- The payload schema version, the envelope format and the grant format stay at 1. Nothing was
  released under the earlier shapes.

## Consequences

- Good, because none of the fold's rules trusts a clock value any more. The clock still gives
  the order. It no longer gives anyone a way to go first.
- Good, because a removed or stolen PC can write nothing new and replace nothing it wrote,
  once the rotation that removes it is folded.
- Good, because after a shred a PC holds nothing of the tender to read, with or without the
  store key. A test reads every decrypted page of the store back.
- Bad, because between the loss of the Authority's PC and the successor's first rotation the
  lost PC still writes and rotates as the Authority. The fold cannot tell them apart until a
  rotation by the active Authority's PC is in the stream. That rotation closes the window for
  everything written after it. What the lost PC wrote inside the window stands if the
  successor's PC had settled it when it rotated. The runbooks say to rotate every open tender
  at once.
- Bad, because a PC whose clock runs more than ten minutes ahead has its events held by its
  peers until their clocks catch up. A PC whose clock runs far behind holds its peers' events
  in the same way. Alert N-19 warns the key holder about the clock.
- Bad, because a key holder can still sign one of its own sequence numbers twice. If no other
  PC has built on the first event yet, or if a second key holder signs for the copy, the
  earlier clock value wins. Every PC still agrees, and every PC reports the refused event.
  The device's two signatures on one number are proof of what it did.
- Bad, because "met needs evidence" rests on an evidence pointer that other PCs cannot check.
  This is by design: evidence never leaves the PC.
- Bad, because the creator is known by derivation and not by its status in the directory. A
  removed creator PC that can still write to the Work Pack can fill the first key slot of a PC
  added afterwards, for the tenders it created, before the Authority does. That PC then cannot
  read those tenders until the name is freed. This denies access and discloses nothing.
- Bad, because the cap on the directory at signing is the Authority client's own check. Other
  PCs can only refuse more than seven active devices.
- Neutral, because a UUIDv7 leaves 74 bits for the digest in a Work Pack ID. Writing a creation
  event for someone else's Work Pack needs a second preimage of those bits.
- Neutral, because any key holder may still add a requirement to any section (FR-01). A lead
  can add a pass/fail requirement to another section and so block its gate until the Authority
  acknowledges it. This is visible to every PC and is not changed here.

Revisit when the Authority can choose a cut-off by hand, when a pilot needs more than two key
holders to collude before an event can be exchanged, or when Work Pack IDs can be longer than a
UUID.

## Confirmation

- `crates/kotev-domain/tests/fold_hardening.rs` holds one test for each attack and each branch
  of rules A, B, D and E, among them
  `b_once_its_successor_has_rotated_a_lost_authority_pc_cannot_back_date_a_withdraw_and_shred_or_a_rotation`,
  `b_what_a_lost_authority_pc_rotated_while_it_held_the_key_still_applies_in_a_replay`,
  `b_until_its_successor_rotates_a_lost_authority_pc_still_writes_and_that_rotation_closes_the_window`,
  `b_a_removed_pc_cannot_displace_its_own_earlier_event_by_signing_its_number_again`,
  `a_an_event_another_pc_has_built_on_is_not_displaced_by_a_back_dated_event_with_its_number`,
  `d_a_refused_event_with_the_largest_clock_value_holds_no_later_event_back` and
  `e_only_those_who_run_the_bid_take_a_requirement_off_the_list_and_only_for_an_addendum`.
- `crates/kotev-domain/tests/fold_properties.rs`:
  `b_no_number_clock_value_or_arrival_order_lets_a_removed_pc_apply_an_event_its_removal_had_not_seen`
  and
  `a_each_pc_applies_its_events_in_sequence_whatever_a_modified_client_signs_and_in_any_arrival_order`.
- `crates/kotev-domain/src/hlc.rs`:
  `d_the_largest_clock_value_has_no_successor_and_the_author_is_told`.
- `crates/kotev-domain/src/time.rs`:
  `g_zone_rules_come_from_the_database_bundled_with_the_app_not_from_the_operating_system`.
- `crates/kotev-app/tests/service.rs`:
  `d_an_event_whose_clock_is_more_than_ten_minutes_ahead_is_held_until_this_pcs_clock_catches_up`.
- `crates/kotev-crypto/src/creation.rs`, `envelope.rs`, `grant.rs` and `directory.rs`:
  `c_a_work_pack_id_is_a_uuid_v7_of_the_creation_time_that_only_its_creator_derives`,
  `c_a_second_key_holder_cannot_write_a_creation_event_for_a_work_pack_that_exists`,
  `c_the_first_key_comes_from_the_creator_or_the_authority_and_a_later_key_only_from_the_authority`
  and `c_01_a_directory_with_more_active_devices_than_the_package_has_keys_cannot_be_signed`.
- `crates/kotev-store/tests/shred.rs`:
  `fr_23_fr_88_after_a_shred_no_page_of_the_store_holds_the_title_a_requirement_quote_a_draft_or_a_key`
  reads every decrypted page of the store file after a shred.
- `crates/kotev-sync/tests/hardening.rs` and `key_management.rs` run the real store, the real
  cryptography and a shared folder together:
  `b_a_removed_pc_that_back_dates_an_event_under_its_old_key_is_refused_on_every_pc`,
  `d_an_event_with_the_largest_clock_value_is_held_by_every_pc_and_the_tender_goes_on`,
  `c_a_key_of_an_insiders_own_making_in_another_pcs_first_slot_is_refused_and_reported` and
  `fr_23_fr_88_after_a_shred_a_pull_cannot_decrypt_the_work_pack_and_the_pc_holds_no_key_event_or_draft_of_it`.
- Each rule was broken on purpose in a private copy of the workspace, and a test named for it
  went red.
